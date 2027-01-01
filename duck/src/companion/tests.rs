//! The whole companion in a room of its own: what it sends moves a duck, and what that duck then
//! senses is all it knows.
use super::host::{ground, Around, Companion, Idle, Trackers};
use super::play_modes::{BeatTracker, BALL_RADIUS_M, COME_M, FOLLOW_M, NEAR_M};
use super::*;
use crate::ai::room::{sightings_of, wonders_of};
use crate::ai::wake::{understand, Heard};
use crate::world::entities::{EntityKind, WorldEntity};
use crate::world::WorldSnapshot;
use crate::ai::tools::{Act, Now};
use crate::daemon::sim::SimTransport;
use crate::daemon::tof::{direction, place, sensor_m, turn, HEAD_LINK};
use crate::daemon::world::{Block, SimWorld};
use crate::link::{kind, TOF_ZONES};
use crate::test_alloc::measured;
use crate::types::{DuckSnapshot, DuckSource, Motion, Notice, OperatorStop, UiCmd, TOF_NO_TARGET, TOF_VALID};
use fab_microduck::behavior::{DuckMode, StopCause};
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
    hands: bool,
    acts: Vec<Act>,
    cues: Vec<Cue>,
    skills: Vec<SkillRequest>,
    /// What the duck says to a skill. As in the simulator, every other command wipes that out, and it
    /// tells only what is left six times a second.
    objects: Option<Notice>,
    says: Notice,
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
            time: 0., hands: false, acts: Vec::with_capacity(64), cues: Vec::with_capacity(64), skills: Vec::with_capacity(8), objects: None, says: Notice::None,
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
        let eye = place(&head, sensor_m(self.duck.is_stock_body));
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
        let now = Now { at: self.time, duck: &self.duck, stopped: false, paused: false, hands: self.hands, sees: true, mute: None, docked: false };
        self.cues.extend(self.companion.tick(&now, &self.around, &mut self.acts));
        for act in &self.acts {
            if let (Some(notice), Act::Send(command)) = (self.objects, act) {
                self.says = if matches!(command.unscoped(), UiCmd::Skill(_)) { notice } else { Notice::None };
            }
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
        if self.duck.mode.is_balancing() {
            self.duck.mode = if self.walk == [0.; 3] { DuckMode::Stand } else { DuckMode::Walk };
        }
        if self.objects.is_some() && (self.time * 60.).round() as u32 % 10 == 0 {
            self.duck.notice = self.says;
        }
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
        e_stop: false, in_hand: false, fallen: false, rising: false, can_rise: true, balancing: true, is_busy: false, is_walking: true, lean_rad: 0., place: [0.; 2], heading: 0.,
        torso: [1., 0., 0., 0.], head_at: [0.02, 0., 0.22], feet: [[0.05, 0.03], [0.05, -0.03]], is_stock_body: false,
        gait: Gait { cruise: 0.1, slow: 0.06, turn: 0.6 }, person: None, ball: None, ground: Ground { floor: true, ..Ground::default() }, listening: false,
        thinking: false, ponders: false, hint: None, docked: false, dark: false, speech: None, shown: false, beat: None, alone: Alone { roams: true, has_tof: true, ..Alone::default() },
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
                assert!(!never_rests && step as f32 * STEP_S > LINGERS_S && engine.head.at.iter().all(|v| v.abs() < 0.05), "{step}: {:?}", engine.head.at);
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
    let (mut head, mut speed, mut body) = ([0f32; 4], [0f32; 4], [0f32; 3]);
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
            assert!(out.head[k].abs() <= gaze::HEAD_MOST[k] && (out.head[k] - head[k]).abs() <= gaze::POSE_SPEED * STEP_S * 1.001, "step {step}, joint {k}: {:?}", out.head);
            let now = (out.head[k] - head[k]) / STEP_S;
            assert!((now - speed[k]).abs() <= gaze::POSE_ACCEL * STEP_S * 1.01, "step {step}, joint {k}: from {} to {now} rad/s", speed[k]);
            speed[k] = now;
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
fn of_two_who_sit_side_by_side_it_looks_at_the_one_it_hears() {
    let at = |yaw: f32| [2. * yaw.cos(), 2. * yaw.sin(), 0.5];
    let mut engine = awake();
    // One is in view all the time, and the other one, a bit to the left, speaks up.
    for (voice, age_s, looks) in [(None, 0., 0.), (Some(0.45), 0., 0.45), (Some(0.45), HINT_S - 0.5, 0.45), (Some(-0.45), 0., -0.45), (Some(0.14), 0., 0.), (Some(0.45), HINT_S + 0.1, 0.)] {
        let hint = voice.map(|yaw| Sighting { at: at(yaw), age_s });
        let input = CompanionInputs { person: seen(at(0.)), hint, listening: true, ..inputs() };
        let yaw = (0..180).map(|_| engine.step(1. / 60., &input).head[2]).last().unwrap();
        assert!((yaw - looks).abs() < 0.12, "{voice:?} heard {age_s} s ago: {yaw}");
    }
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

/// Nobody sees the person here but the world, whose map lies turned and moved against the duck's own frame.
#[test]
fn told_to_come_it_walks_to_the_person_on_the_map_and_stops_before_them() {
    assert_eq!(understand("Elvis, come here!", false), (Heard::Play(Play::ComeOver), true));
    let mut room = Room::new();
    let person = [1.1f32, 0.5, 0.9];
    let (sin, cos) = 0.7f32.sin_cos();
    let on_map = |[x, y]: [f32; 2]| [2. + x * cos - y * sin, -1. + x * sin + y * cos];
    room.companion.begin(Play::ComeOver);
    let mut ended = None;
    while ended.is_none() && room.time < 60. {
        let mut world = WorldSnapshot { at: room.time, source: DuckSource::Sim, ..WorldSnapshot::default() };
        (world.stance.at, world.stance.yaw) = (on_map(room.at), room.heading + 0.7);
        let [x, y] = on_map([person[0], person[1]]);
        let mut somebody = WorldEntity::default();
        (somebody.kind, somebody.head, somebody.last_seen_s) = (EntityKind::Person, Some([x, y, person[2]]), room.time);
        world.entities[0] = Some(somebody);
        let (found, ball, trackers) = sightings_of(&world, &room.duck, room.time);
        let found_at = found.unwrap().at;
        assert!((found_at[0] - person[0]).hypot(found_at[1] - person[1]) < 1e-3 && ball.is_none() && trackers.person);
        room.companion.person = found;
        room.frame();
        ended = room.companion.ended.take();
    }
    assert_eq!((ended, room.walk), (Some((Play::ComeOver, Outcome::Done)), [0.; 3]));
    assert!((room.far_from(person) - COME_M).abs() < 0.12, "{} m before them", room.far_from(person));
}

#[test]
fn at_a_cliff_or_an_obstacle_it_does_not_coast() {
    let full = CompanionInputs { gait: Gait { cruise: 0.32, slow: 0.27, turn: 1.2 }, person: seen(FACE), ..inputs() };
    for ground in [Ground { edge: true, ..full.ground }, Ground { floor: false, ..full.ground }, Ground { ahead_m: NEAR_M - 0.01, ..full.ground }] {
        for play in [Play::ComeOver, Play::FollowMe] {
            let mut engine = awake();
            engine.play(play);
            assert_eq!((0..100).map(|_| engine.step(STEP_S, &full).walk[0]).last(), Some(0.32));
            for _ in 0..50 {
                assert_eq!(engine.step(STEP_S, &CompanionInputs { ground, ..full }).walk[0], 0., "{ground:?}");
            }
        }
    }
}

#[test]
fn before_an_obstacle_the_walk_ends_at_once_also_between_two_commands() {
    for later in 0..3 {
        let mut room = Room::new();
        room.person = Some([2.5, 0.5, 0.9]);
        room.companion.begin(Play::ComeOver);
        (0..120).for_each(|_| room.frame());
        let drives = |room: &Room| room.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(_))));
        assert!((0..4).any(|_| { room.frame(); drives(&room) }) && room.walk[0] > 0.2);
        (0..later).for_each(|_| room.frame());
        let x = f64::from(room.at[0]) + 0.17;
        room.world.blocks[0] = Block { min: [x, -2., 0.], max: [x + 0.1, 2., 0.3] };
        room.sense();
        // A frame may come between two steps.
        (0..2).for_each(|_| room.frame());
        assert!(room.walk[0] == 0. && room.walk[2] != 0., "{later} frames after a command: {:?}", room.walk);
    }
}

#[test]
fn only_the_ball_itself_is_no_obstacle_to_its_kick() {
    let ball = [0.25, 0., BALL_RADIUS_M];
    let ahead_m = |block: Option<Block>| {
        let mut room = Room::new();
        (room.duck.ball, room.head) = (ball, [0., 0.6, 0., 0.]);
        room.world.blocks[0] = block.unwrap_or(FAR_AWAY);
        room.sense();
        ground(&room.duck, room.at, room.heading, Some([ball[0], ball[1]])).ahead_m
    };
    let beside = Block { min: [0.235, 0.025, 0.], max: [0.265, 0.055, 0.1] };
    assert_eq!(ahead_m(None), f32::INFINITY);
    assert!(ahead_m(Some(beside)) < 0.3, "10 cm high, right beside it");
    // Behind the ball it takes the kick's room.
    let mut room = Room::new();
    room.duck.ball = [0.5, 0., BALL_RADIUS_M];
    room.world.blocks[0] = Block { min: [0.525, -0.03, 0.], max: [0.55, 0.03, 0.1] };
    let how = room.play(Play::KickBall, 90);
    assert!(how.is_some_and(|how| how != Outcome::Done) && room.skills.is_empty(), "{how:?} {:?}", room.skills);
}

#[test]
fn it_kicks_only_if_all_is_well_in_that_very_step() {
    let ready = CompanionInputs { ball: seen([0.09, 0.03, BALL_RADIUS_M]), ..inputs() };
    let until_kick = |engine: &mut CompanionEngine| (0..200).position(|_| engine.step(STEP_S, &ready).skill.is_some());
    let begin = || {
        let mut engine = awake();
        engine.play(Play::KickBall);
        engine
    };
    let kicks_at = until_kick(&mut begin()).expect("nothing is in its way");
    let ground = |ground| CompanionInputs { ground, ..ready };
    for (upset, why) in [
        (ground(Ground { edge: true, ..ready.ground }), Outcome::Edge),
        (ground(Ground { floor: false, ..ready.ground }), Outcome::Blind),
        (ground(Ground { ahead_m: 0.1, ..ready.ground }), Outcome::Blocked),
        (CompanionInputs { lean_rad: 0.5, ..ready }, Outcome::GaveUp),
        (CompanionInputs { lean_rad: f32::NAN, ..ready }, Outcome::GaveUp),
        (CompanionInputs { balancing: false, ..ready }, Outcome::GaveUp),
        (CompanionInputs { in_hand: true, ..ready }, Outcome::PickedUp),
        (CompanionInputs { fallen: true, ..ready }, Outcome::Fell),
        (CompanionInputs { e_stop: true, ..ready }, Outcome::Stopped),
    ] {
        // It comes up in the last step before the kick, and stays.
        let mut engine = begin();
        (0..kicks_at).for_each(|_| assert_eq!(engine.step(STEP_S, &ready).skill, None));
        let ended = (0..200).find_map(|_| {
            let out = engine.step(STEP_S, &upset);
            assert_eq!(out.skill, None, "{why:?}");
            out.ended
        });
        assert_eq!(ended, Some((Play::KickBall, why)));
    }
    // It sways for a moment: the pause begins anew.
    let mut engine = begin();
    (0..kicks_at).for_each(|_| _ = engine.step(STEP_S, &ready));
    assert_eq!(engine.step(STEP_S, &CompanionInputs { lean_rad: 0.5, ..ready }).skill, None);
    assert!(until_kick(&mut engine).is_some_and(|steps| steps >= 29));
    // Where its feet are is not known.
    let lost = CompanionInputs { feet: [[f32::NAN; 2]; 2], ..ready };
    let mut engine = begin();
    (0..500).map(|_| engine.step(STEP_S, &lost)).for_each(|out| assert_eq!((out.skill, out.walk), (None, [0.; 3])));
}

#[test]
fn it_backs_off_from_the_ball_only_over_floor_it_has_walked() {
    let at = |x| CompanionInputs { ball: seen([x, 0.03, BALL_RADIUS_M]), ..inputs() };
    for (approach, most) in [(0, 0.), (150, 0.085)] {
        let mut engine = awake();
        engine.play(Play::KickBall);
        (0..approach).for_each(|_| assert!(engine.step(STEP_S, &at(0.6)).walk[0] >= 0.));
        // The ball rolls under its foot and stays there.
        let (mut back, mut ended) = (0., None);
        for _ in 0..500 {
            let out = engine.step(STEP_S, &at(0.03));
            back -= out.walk[0].min(0.) * STEP_S;
            ended = ended.or(out.ended);
        }
        assert_eq!(ended, Some((Play::KickBall, Outcome::GaveUp)));
        assert!(back <= most && (back > 0.) == (approach > 0), "{back} m back");
    }
    // Held back all the way, it has walked nowhere.
    for held in [CompanionInputs { balancing: false, ..at(0.6) }, CompanionInputs { lean_rad: 0.6, ..at(0.6) }, CompanionInputs { ground: Ground::default(), ..at(0.6) }] {
        let mut engine = awake();
        engine.play(Play::KickBall);
        (0..100).for_each(|_| assert_eq!(engine.step(STEP_S, &held).walk, [0.; 3]));
        let ended = (0..100).find_map(|_| {
            let out = engine.step(STEP_S, &at(0.03));
            assert_eq!(out.walk[0], 0.);
            out.ended
        });
        assert_eq!(ended, Some((Play::KickBall, Outcome::GaveUp)));
    }
    // Told to walk, it does something else, or it has turned since: nothing it knows is behind it.
    let turned = |i, heading: f32| CompanionInputs { heading, place: [0.03 - 0.03 * heading.cos(), 0.03 - 0.03 * heading.sin()], ..i };
    for (approach, heading, may) in [
        (CompanionInputs { is_busy: true, ..at(0.6) }, 0., false), (CompanionInputs { is_walking: false, ..at(0.6) }, 0., false),
        (at(0.6), 0.1, true), (at(0.6), 0.5, false), (at(0.6), -0.5, false),
    ] {
        let mut engine = awake();
        engine.play(Play::KickBall);
        assert!((0..100).map(|_| engine.step(STEP_S, &approach).walk[0]).last().unwrap() > 0.05);
        let back = (0..100).any(|_| engine.step(STEP_S, &turned(at(0.03), heading)).walk[0] < 0.);
        assert_eq!(back, may, "{heading} {} {}", approach.is_busy, approach.is_walking);
    }
    // The ball rolls on to its other side: it turns there, and does not coast backwards.
    let mut engine = awake();
    engine.play(Play::KickBall);
    (0..150).for_each(|_| _ = engine.step(STEP_S, &at(0.6)));
    assert!((0..10).map(|_| engine.step(STEP_S, &at(0.03)).walk[0]).last().unwrap() < -0.05);
    let out = engine.step(STEP_S, &CompanionInputs { ball: seen([0.08, 0.08, BALL_RADIUS_M]), ..inputs() });
    assert!(out.walk[0] == 0. && out.walk[2] > 0., "{:?}", out.walk);
}

#[test]
fn what_is_no_place_is_no_target() {
    let nan = f32::NAN;
    let sound = CompanionInputs { person: seen([1., 0., 0.9]), ball: seen([0.09, 0.03, BALL_RADIUS_M]), ..inputs() };
    let with = |sighting| CompanionInputs { person: Some(sighting), ball: Some(sighting), ..sound };
    for i in [
        with(Sighting { at: [nan, 0., 0.02], age_s: 0. }), with(Sighting { at: [0.09, nan, 0.02], age_s: 0. }), with(Sighting { at: [0.09, 0.03, nan], age_s: 0. }),
        with(Sighting { at: [f32::INFINITY, 0., 0.02], age_s: 0. }), with(Sighting { at: [0.09, 0.03, 0.02], age_s: nan }),
        CompanionInputs { heading: nan, ..sound }, CompanionInputs { place: [0., nan], ..sound },
    ] {
        for play in [Play::ComeOver, Play::FollowMe, Play::KickBall] {
            let mut engine = awake();
            engine.play(play);
            let ended = (0..2000).find_map(|_| {
                let out = engine.step(STEP_S, &i);
                assert!(out.walk[0] == 0. && out.walk[2].is_finite() && out.skill.is_none() && out.head.iter().all(|v| v.is_finite()), "{play:?}: {out:?}");
                out.ended
            });
            assert_eq!(ended, Some((play, Outcome::NotFound)));
        }
    }
}

#[test]
fn what_was_seen_long_ago_is_not_walked_to() {
    // Before it woke up, in frames as they come or in one long one; and while the frames are slow.
    for (frames, gap) in [(60 * 5, 0.), (0, 120.), (3, 2.)] {
        let mut room = Room::new();
        room.frame();
        room.companion.person = Some(Sighting { at: [1.5, 0., 0.9], age_s: 0. });
        for _ in 0..frames {
            room.time += gap;
            room.frame();
        }
        assert!(!room.companion.engine.is_awake());
        room.time += if frames == 0 { gap } else { 0. };
        room.companion.begin(Play::ComeOver);
        for _ in 0..120 {
            room.frame();
            assert!(room.walk == [0.; 3] && room.cues.is_empty(), "{frames} {gap}: {:?}", room.cues);
        }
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
    // Nothing was ever measured, as on a robot without the sensor: no edge is made up, and no step taken.
    let mut room = Room::new();
    (room.floor_to, room.person) = (-9., Some([2., 0., 0.6]));
    room.sense();
    assert_eq!((room.play(Play::ComeOver, 30), room.at), (Some(Outcome::Blind), [0.; 2]));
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
        let now = Now { at: f64::from(step) * f64::from(STEP_S), duck: &sim.snapshot, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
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
    // Music around the limit is danced to in one way, the one it began with.
    for (before, nods) in [(120f32, 24..=29), (200., 12..=15)] {
        let mut engine = awake();
        engine.play(Play::Dance);
        let (mut beats, mut heads) = (0f32, vec![]);
        for step in 0..1000 {
            let bpm = if step < 400 { before } else { 160. + 7. * (step as f32 * STEP_S * 5.).sin() };
            beats += bpm / 60. * STEP_S;
            let out = engine.step(STEP_S, &CompanionInputs { beat: Some(Beat { bpm, phase: beats.fract() }), ..inputs() });
            if step >= 500 {
                heads.push(out.head[1]);
            }
        }
        let count = heads.windows(3).filter(|w| w[1] > w[0] && w[1] >= w[2] && w[1] > 0.03).count();
        assert!(nods.contains(&count), "from {before}: {count} nods in 10 s");
    }
    let mut engine = awake();
    engine.play(Play::Dance);
    let ended = (0..2000).find_map(|_| engine.step(STEP_S, &inputs()).ended);
    assert_eq!(ended, Some((Play::Dance, Outcome::Done)));

    // Standing freely: deep knee bounce, big hip sway and torso lean with feet safely planted (no Drive).
    let mut engine = awake();
    engine.play(Play::Dance);
    let (mut min_h, mut max_roll, mut max_pitch) = (0f32, 0f32, 0f32);
    for _ in 0..300 {
        let out = engine.step(STEP_S, &inputs());
        min_h = min_h.min(out.body[0]);
        max_roll = max_roll.max(out.body[1].abs());
        max_pitch = max_pitch.max(out.body[2].abs());
        assert_eq!(out.walk, [0.; 3]);
    }
    assert!(min_h < -0.020 && max_roll > 0.10 && max_pitch > 0.07, "{min_h} {max_roll} {max_pitch}");

    // A transient refusal while limp, holding, or standing up — even if still visible on the first standing frame —
    // never blacklists Head or BodyPose once standing.
    for (mode, fallen, policy_mode) in [
        (DuckMode::Limp, false, "limp"),
        (DuckMode::Idle, true, "held"),
        (DuckMode::Stand, false, "stand_up"),
    ] {
        let mut room = Room::new();
        room.companion.idle = Idle::Full;
        (room.duck.source, room.duck.mode, room.duck.fallen, room.duck.notice) = (DuckSource::LiveLink, mode, fallen, Notice::Refused(kind::HEAD));
        room.duck.telemetry.policy_mode = crate::link::ShortStr::of(policy_mode);
        room.frame();
        // Sticky notice still present on the first frame after standing up.
        (room.duck.mode, room.duck.fallen) = (DuckMode::Stand, false);
        room.duck.telemetry.policy_mode = crate::link::ShortStr::of("walk");
        room.frame();
        room.duck.notice = Notice::None;
        room.companion.begin(Play::Dance);
        let mut sent_head = false;
        let mut sent_body = false;
        for _ in 0..120 {
            room.frame();
            sent_head |= room.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::Head(_)))));
            sent_body |= room.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::BodyPose(_)))));
        }
        assert_eq!((room.companion.engine.playing(), room.companion.ended, sent_head, sent_body), (Some(Play::Dance), None, true, true), "{mode:?} {policy_mode}");
    }

    // Active idle stays awake and keeps glancing in a lit room past DOZES_S, while still dozing in the dark.
    let mut lit = awake();
    lit.never_rests = true;
    let mut yaw_after_doze = 0f32;
    for step in 0..15_000 {
        let out = lit.step(STEP_S, &inputs());
        if step > 12_500 {
            yaw_after_doze = yaw_after_doze.max(out.head[2].abs());
        }
    }
    assert!(yaw_after_doze > 0.15, "idle glances should keep going in a lit room: {yaw_after_doze}");
    let mut dark = awake();
    dark.never_rests = true;
    let dark_in = CompanionInputs { dark: true, ..inputs() };
    let mut dark_out = CompanionOutput::STILL;
    for _ in 0..2_000 {
        dark_out = dark.step(STEP_S, &dark_in);
    }
    assert!(dark_out.feelings[Emotion::Sleepy as usize] > 0.5, "should still doze in the dark: {:?}", dark_out.feelings);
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
    let mut room = loose(Idle::Full, true);
    (room.cues, room.skills) = (Vec::with_capacity(256), Vec::with_capacity(64));
    assert_eq!(measured(|| (0..3600).for_each(|_| room.frame())), 0, "let loose");
    let mut engine = awake();
    let i = CompanionInputs { person: seen(FACE), listening: true, ..inputs() };
    assert_eq!(measured(|| (0..500).for_each(|_| _ = engine.step(STEP_S, &i))), 0);
}

#[test]
fn a_limp_duck_is_never_got_up_against_somebodys_will() {
    use {DuckMode::*, DuckSource::*};
    for (source, mode, stop, by_operator, gets_up) in [
        (Sim, EmergencyStop, Some(StopCause::Fell), false, true),
        // The operator has pressed Relax after the fall, which leaves its cause in place.
        (Sim, Limp, Some(StopCause::Fell), true, false),
        (Sim, Limp, None, false, false),
        (Sim, EmergencyStop, Some(StopCause::ServoLost), false, false),
        (LiveLink, Limp, None, false, false),
        (LiveLink, Limp, Some(StopCause::Fell), false, false),
        (LiveLink, EmergencyStop, None, false, false),
        (LiveLink, Idle, None, false, false),
    ] {
        let mut room = Room::new();
        (room.duck.source, room.around.listening) = (source, true);
        (0..60).for_each(|_| room.frame());
        (room.duck.mode, room.duck.stop, room.duck.fallen) = (mode, stop, true);
        room.duck.limp = !mode.has_torque();
        room.frame();
        if by_operator {
            room.companion.yield_to_operator();
        }
        for frame in 0..600 {
            // It may fall asleep and wake up again meanwhile.
            if frame == 200 {
                room.companion.sleep();
            }
            room.frame();
            assert!(!room.acts.contains(&Act::Send(UiCmd::Enable)));
        }
        assert_eq!(room.skills.contains(&SkillRequest::StandUp), gets_up, "{source:?} {mode:?} {stop:?} {by_operator}: {:?}", room.skills);
    }
}

#[test]
fn a_simulated_duck_found_lying_after_a_change_is_left_so_until_it_has_stood() {
    let mut room = Room::new();
    room.around.listening = true;
    let falls = |room: &mut Room| (room.duck.mode, room.duck.stop, room.duck.fallen) = (DuckMode::Limp, Some(StopCause::Fell), true);
    falls(&mut room);
    // To the robot and back.
    (0..2).for_each(|_| _ = room.companion.change_duck());
    (0..600).for_each(|_| room.frame());
    assert_eq!(room.skills, []);
    (room.duck.mode, room.duck.stop, room.duck.fallen) = (DuckMode::Stand, None, false);
    (0..60).for_each(|_| room.frame());
    falls(&mut room);
    (0..600).for_each(|_| room.frame());
    assert_eq!(room.skills, [SkillRequest::StandUp]);
}

#[test]
fn a_kick_that_the_simulator_refuses_is_not_tried_again() {
    for notice in [Notice::NeedsPolicy(SkillRequest::KickLeft), Notice::MustStand] {
        let mut room = Room::new();
        (room.duck.ball, room.objects) = ([0.5, 0.05, BALL_RADIUS_M], Some(notice));
        assert_eq!((room.play(Play::KickBall, 60), room.skills.len()), (Some(Outcome::Refused), 1), "{notice:?}");
    }
}

#[test]
fn what_the_duck_refuses_after_it_took_the_kick_is_no_refusal_of_it() {
    use SkillRequest::{KickLeft, KickRight, Roulade};
    // Frames after the kick; it is given 0.3 s to be refused.
    for (after, notice, ends) in [
        (6, Notice::NeedsPolicy(KickLeft), true), (6, Notice::MustStand, true), (6, Notice::Busy(Roulade), true),
        (6, Notice::NeedsPolicy(KickRight), false), (6, Notice::NeedsPolicy(Roulade), false),
        (17, Notice::Busy(Roulade), false),
        (30, Notice::NeedsPolicy(KickLeft), false), (30, Notice::MustStand, false), (30, Notice::Busy(Roulade), false),
    ] {
        let mut room = Room::new();
        room.duck.ball = [0.5, 0.05, BALL_RADIUS_M];
        room.companion.begin(Play::KickBall);
        assert!((0..60 * 60).any(|_| { room.frame(); !room.skills.is_empty() }));
        assert_eq!(room.skills, [KickLeft]);
        (0..after).for_each(|_| room.frame());
        room.duck.notice = notice;
        (0..60).for_each(|_| room.frame());
        assert_eq!(room.companion.ended, ends.then_some((Play::KickBall, Outcome::Refused)), "{after} {notice:?}");
    }
}

#[test]
fn a_stop_that_the_duck_reports_ends_the_game() {
    for (source, mode, stop, is_silent) in [
        (DuckSource::LiveLink, DuckMode::EmergencyStop, None, true),
        (DuckSource::LiveLink, DuckMode::Stand, Some(StopCause::Requested), true),
        (DuckSource::Sim, DuckMode::EmergencyStop, Some(StopCause::ServoFault), true),
        // Relaxed by somebody.
        (DuckSource::LiveLink, DuckMode::Limp, None, false),
    ] {
        for play in [Play::ComeOver, Play::Dance] {
            let mut room = Room::new();
            (room.person, room.duck.source) = (Some([2.5, 0., 0.9]), source);
            room.companion.begin(play);
            (0..120).for_each(|_| room.frame());
            assert_eq!((room.companion.engine.playing(), room.walk[0] > 0.), (Some(play), play == Play::ComeOver));
            (room.duck.mode, room.duck.stop) = (mode, stop);
            assert_eq!(room.duck.operator_stop, OperatorStop::None);
            room.frame();
            assert_eq!((room.companion.engine.playing(), room.companion.ended), (None, Some((play, Outcome::Stopped))), "{mode:?}");
            for _ in 0..120 {
                assert!(!is_silent || room.acts.is_empty(), "{:?}", room.acts);
                assert!(!room.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Scoped(..)))), "{:?}", room.acts);
                room.frame();
            }
            // It is got up again, and does not go on with that.
            (room.duck.mode, room.duck.stop, room.walk) = (DuckMode::Stand, None, [0.; 3]);
            (0..60).for_each(|_| room.frame());
            assert_eq!((room.companion.engine.playing(), room.walk), (None, [0.; 3]));
        }
    }
}

#[test]
fn a_robot_that_refuses_ends_the_game_and_says_so() {
    let live = || {
        let mut room = Room::new();
        (room.person, room.duck.source, room.duck.ball) = (Some([2.5, 0., 0.9]), DuckSource::LiveLink, [-9., 0., 0.]);
        room
    };
    for (of, play, ends) in [
        (kind::DRIVE, Play::FollowMe, true), (kind::HEAD, Play::FollowMe, true), (kind::HEAD, Play::Dance, true),
        // It does without these.
        (kind::BODY_POSE, Play::FollowMe, false), (kind::BEAK, Play::Dance, false), (kind::FLASHLIGHT, Play::Dance, false),
    ] {
        let mut room = live();
        room.companion.begin(play);
        (0..120).for_each(|_| room.frame());
        room.duck.notice = Notice::Refused(of);
        (0..30).for_each(|_| room.frame());
        assert_eq!(room.companion.ended, ends.then_some((play, Outcome::Refused)), "{of:#x}");
        assert_eq!(room.walk[0] > 0., !ends && play == Play::FollowMe);
    }
    // An old refusal, of a stick that the operator held, is not one of this walk; one that stays is.
    for is_old in [true, false] {
        let mut room = live();
        room.duck.notice = Notice::Refused(kind::DRIVE);
        room.companion.begin(Play::FollowMe);
        for _ in 0..240 {
            let walked = room.walk[0] > 0.;
            room.frame();
            if is_old && walked {
                room.duck.notice = Notice::None;
            }
        }
        assert_eq!(room.companion.ended, (!is_old).then_some((Play::FollowMe, Outcome::Refused)));
    }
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

/// A duck that the operator has let loose.
fn loose(idle: Idle, sees_floor: bool) -> Room {
    let mut room = Room::new();
    room.companion.idle = idle;
    if !sees_floor {
        room.floor_to = f64::NEG_INFINITY;
        room.sense();
    }
    let now = Now { at: 0., duck: &room.duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
    assert_eq!(room.companion.animate(&now), Ok(()));
    room
}

fn status(room: &Room) -> String {
    let mut out = String::new();
    room.companion.tell_animate(&mut out);
    out
}

#[test]
fn let_loose_it_looks_around_roams_picks_and_gets_up_again() {
    for sees_floor in [true, false] {
        let mut room = loose(Idle::Full, sees_floor);
        let (mut told, mut far) = (Vec::new(), 0f32);
        for _ in 0..120 * 60 {
            room.frame();
            let [ahead, _, turn] = room.walk;
            assert!(ahead == 0. || ahead.abs() >= 0.25, "{ahead} m/s does not move it");
            assert!(ahead != 0. || turn == 0. || turn.abs() >= 1.2 - 1e-4, "{turn} rad/s does not turn it");
            far = far.max(room.at[0].hypot(room.at[1]));
            let words = room.companion.engine.animated().unwrap().words();
            if !told.contains(&words) {
                told.push(words);
            }
        }
        assert!(["looking around", "roaming", "trying ground pick", "inspecting"].iter().all(|words| told.contains(words)), "{told:?}");
        assert!(status(&room).starts_with("Animate · ") && room.skills.contains(&SkillRequest::GroundPick) && (0.3..2.5).contains(&far), "{far} m, {:?}", room.skills);

        // It falls, and nothing gets it up.
        room.skills.clear();
        (room.duck.mode, room.duck.stop, room.duck.fallen) = (DuckMode::EmergencyStop, Some(StopCause::Fell), true);
        for _ in 0..60 * 60 {
            room.frame();
            assert_eq!(room.walk, [0.; 3]);
        }
        assert_eq!(room.skills, [SkillRequest::StandUp; 3]);
        assert_eq!(status(&room), "Animate · paused: it lies there, put it on its feet");
        // Somebody has put it on its feet.
        (room.duck.mode, room.duck.stop, room.duck.fallen) = (DuckMode::Stand, None, false);
        room.skills.clear();
        assert!((0..60 * 60).any(|_| { room.frame(); room.walk != [0.; 3] }) && !room.skills.contains(&SkillRequest::StandUp));
    }
}

#[test]
fn let_loose_on_a_desk_only_its_head_lives() {
    for idle in [Idle::HeadOnly, Idle::Still] {
        let mut room = loose(idle, true);
        let (mut yaw, mut beak) = ([0f32; 2], 0);
        for _ in 0..60 * 60 {
            room.frame();
            yaw = [yaw[0].min(room.head[2]), yaw[1].max(room.head[2])];
            beak += room.acts.iter().filter(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::Beak(_))))).count();
            assert!(!room.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(_) | UiCmd::Init | UiCmd::Enable))), "{:?}", room.acts);
        }
        assert!(room.skills.is_empty() && yaw[0] < -0.2 && yaw[1] > 0.2 && beak > 0 && !room.cues.is_empty(), "{yaw:?} {beak} {:?}", room.cues);
        assert!(status(&room).starts_with("Animate (head-only): legs are held still."));
    }
}

#[test]
fn let_loose_it_yields_to_the_operator_and_rests_its_legs_when_it_must() {
    let walks = |room: &mut Room| (0..60 * 60).any(|_| { room.frame(); room.walk != [0.; 3] });
    let causes: [(fn(&mut Room, bool), &str); 4] = [
        (|room, on| room.hands = on, "you drive"),
        (|room, on| room.duck.picked_up = on, "held in a hand"),
        (|room, on| room.duck.telemetry.motor_max_c = if on { 53. } else { 30. }, "motors are hot"),
        (|room, on| room.duck.telemetry.battery_pct = if on { 14. } else { 90. }, "battery is low"),
    ];
    for (cause, words) in causes {
        let mut room = loose(Idle::Full, true);
        // Its own voice is no reason to stop, nor one to go on.
        room.around.speech = Some(0.3);
        assert!(walks(&mut room), "{words}");
        cause(&mut room, true);
        room.frame();
        if room.hands {
            // The stick is the operator's from now on.
            assert!(!room.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(_)))));
            room.walk = [0.; 3];
        }
        room.skills.clear();
        for _ in 0..30 * 60 {
            room.frame();
            assert_eq!(room.walk, [0.; 3], "{words}");
        }
        assert!(room.skills.is_empty() && status(&room).contains(words), "{words}: {:?} {}", room.skills, status(&room));
        cause(&mut room, false);
        assert!(walks(&mut room), "{words}");
    }
    // A stop is no pause.
    let mut room = loose(Idle::Full, true);
    assert!(walks(&mut room));
    room.duck.operator_stop = OperatorStop::Holds;
    room.frame();
    assert!(!room.companion.is_animated() && room.acts.is_empty() && status(&room).is_empty());
    room.duck.operator_stop = OperatorStop::None;
    (0..600).for_each(|_| room.frame());
    assert!(!room.companion.is_animated());
}

#[test]
fn a_robot_that_was_relaxed_where_it_lies_is_left_so_also_when_let_loose() {
    for (mode, gets_up) in [(DuckMode::Stand, true), (DuckMode::Limp, false)] {
        let mut room = Room::new();
        room.duck.source = DuckSource::LiveLink;
        room.companion.idle = Idle::Full;
        let now = Now { at: 0., duck: &room.duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
        room.companion.animate(&now).unwrap();
        (0..60).for_each(|_| room.frame());
        room.skills.clear();
        (room.duck.mode, room.duck.fallen) = (mode, true);
        (0..600).for_each(|_| room.frame());
        assert_eq!(room.skills.contains(&SkillRequest::StandUp), gets_up, "{mode:?}");
    }
}

#[test]
fn let_loose_without_torque_it_stands_up_first_or_gives_up() {
    let mut room = Room::new();
    room.companion.idle = Idle::Full;
    room.duck.mode = DuckMode::Limp;
    let now = Now { at: 0., duck: &room.duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false };
    room.companion.animate(&now).unwrap();
    let mut power = Vec::new();
    for _ in 0..12 * 60 {
        room.frame();
        power.extend(room.acts.iter().filter(|act| matches!(act, Act::Send(UiCmd::Init | UiCmd::Enable))).cloned());
    }
    assert_eq!(power, [Act::Send(UiCmd::Init), Act::Send(UiCmd::Enable)]);
    assert!(!room.companion.is_animated() && room.companion.gave_up.is_some());
}

#[test]
fn what_the_map_knows_of_is_where_a_loose_duck_goes() {
    let room = Room::new();
    let mut world = WorldSnapshot { at: 1., source: DuckSource::Sim, ..WorldSnapshot::default() };
    (world.stance.at, world.stance.yaw) = ([2., -1.], std::f32::consts::FRAC_PI_2);
    let thing = |far: f32, size: f32, seen_at: f64| {
        let mut thing = WorldEntity::default();
        (thing.kind, thing.center, thing.last_seen_s) = (EntityKind::Object, [2., -1. + far, size / 2.], seen_at);
        (thing.low, thing.high) = (thing.center.map(|v| v - size / 2.), thing.center.map(|v| v + size / 2.));
        thing
    };
    // Too large, too long ago, too far away, and the one.
    for (entity, seen) in world.entities.iter_mut().zip([thing(0.4, 0.5, 1.), thing(0.3, 0.05, -60.), thing(2.5, 0.05, 1.), thing(0.8, 0.05, 1.)]) {
        *entity = Some(seen);
    }
    let (_, found) = wonders_of(&world, &room.duck, 1.);
    let [x, y, _] = found.unwrap().at;
    assert!((x - 0.8).abs() < 1e-3 && y.abs() < 1e-3, "{x} {y}");
    world.source = DuckSource::LiveLink;
    assert!(wonders_of(&world, &room.duck, 1.).1.is_none(), "another duck's map");
}
