//! What the model can do with the room: look around, find a thing, walk to it, come over, follow, and kick a
//! ball. The world's thread does the work; here its steering becomes commands for the duck, and only while
//! nothing forbids that. The operator's stop, their hands on the stick, a duck that was picked up or went
//! away, and a world that says nothing new all end it at once.
use super::costmap::{Errand, Outcome, Phase};
use super::entities::{describe, label_of, to_llm_context, Label, WorldEntity};
use super::hub_client::Lane;
use super::{Order, WorldSnapshot};
use crate::ai::tools::{stand_still, Act, Now, Reply, LIVE_WALK_MOST, STOPPED};
use crate::types::{DuckSource, Motion, OperatorStop, Stick, UiCmd};
use makepad_ai_hub::local_llm::ToolSpec;
use makepad_strict_json::{obj, s, Value};

/// Name, description, and the one parameter: its name and what it is.
const TOOLS: [(&str, &str, Option<(&str, &str)>); 7] = [
    ("scan_surroundings", "Turns once around on the spot and looks at everything, then tells what is in the room. Takes about 20 s.", None),
    ("find_object", "Looks for a thing until it is seen, and tells where it is.", Some(("query", "what to look for in one to three plain words, such as red ball"))),
    ("walk_to_object", "Walks up to a thing, around what is in the way and never over an edge; answers when it is there.", Some(("object", "its label, such as chair, or its id from world_summary"))),
    ("come_over", "Walks over to the person, stops before them and looks up at their face. For come here and come over.", None),
    ("follow_me", "Follows the person at a small distance from now on, until stop or another movement. Answers at once.", None),
    ("kick_ball", "Finds the ball, lines up behind it with the foot that suits and kicks it; answers after the kick.", Some(("ball", "which one, such as red; leave it empty for any ball"))),
    ("world_summary", "Tells what is known of the room: where you are, things with id, distance and bearing (positive is left), and the nearest edge to fall off.", None),
];

pub fn specs() -> Vec<ToolSpec> {
    TOOLS.iter().map(|(name, words, parameter)| {
        let (properties, required) = match parameter {
            // Any ball will do.
            Some((key, what)) => (format!(r#""{key}":{{"type":"string","description":"{what}"}}"#), if *key == "ball" { String::new() } else { format!(r#""{key}""#) }),
            None => Default::default(),
        };
        ToolSpec::new(*name, *words, format!(r#"{{"type":"object","properties":{{{properties}}},"required":[{required}],"additionalProperties":false}}"#))
    }).collect()
}

/// A call that was read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorldCall {
    Summary,
    Do(Errand),
}

impl WorldCall {
    /// `None` when it is no tool of this module.
    pub fn read(name: &str, args: &[(String, String)]) -> Option<Result<Self, String>> {
        let (_, _, parameter) = TOOLS.iter().find(|(tool, ..)| *tool == name)?;
        if let Some((extra, _)) = args.iter().find(|(key, _)| parameter.is_none_or(|(name, _)| name != key)) {
            return Some(Err(format!("{name} takes no {extra}")));
        }
        if args.len() > 1 {
            return Some(Err(format!("{} is given twice", args[0].0)));
        }
        let label = label_of(args.first().map_or("", |(_, value)| value));
        let named = |errand: fn(Label) -> Errand| if label.is_empty() { Err(format!("{} is missing", parameter.map_or("", |(key, _)| key))) } else { Ok(Self::Do(errand(label))) };
        Some(match name {
            "scan_surroundings" => Ok(Self::Do(Errand::Scan)),
            "find_object" => named(Errand::Find),
            "walk_to_object" => named(Errand::GoTo),
            "come_over" => Ok(Self::Do(Errand::ApproachPerson)),
            "follow_me" => Ok(Self::Do(Errand::FollowPerson)),
            // The segmenter must know that it is a ball.
            "kick_ball" if label.as_str().contains("ball") => Ok(Self::Do(Errand::AlignAndKickBall(label))),
            "kick_ball" => Ok(Self::Do(Errand::AlignAndKickBall(label_of(&format!("{} ball", label.as_str()))))),
            _ => Ok(Self::Summary),
        })
    }
}

/// How often the duck is told again to walk, s: well inside its own deadman.
const DRIVE_EVERY: f64 = 0.05;
/// How often the head follows, s, and how far it must be off, rad.
const HEAD_EVERY: f64 = 0.1;
const HEAD_OFF: f32 = 0.03;
/// Without news from the world for this long, s, the duck stands still.
const QUIET: f64 = 0.4;
/// No errand but following takes longer, s.
const LONGEST: f64 = 120.;

struct Running {
    name: &'static str,
    errand: Errand,
    number: u32,
    began: f64,
    /// The duck that it is for.
    duck: (DuckSource, u32),
    /// The call was answered, and it goes on.
    is_answered: bool,
    driven: f64,
    turned: f64,
    head: [f32; 4],
}

/// Carries out one errand at a time.
#[derive(Default)]
pub struct WorldTools {
    running: Option<Running>,
    /// Counts the errands.
    number: u32,
}

fn failed(name: &str, why: &str) -> Reply {
    (obj(vec![("ok", Value::Bool(false)), ("tool", s(name)), ("error", s(why))]).to_json(), true)
}

fn done(name: &str, facts: Vec<(&str, Value)>) -> Reply {
    let head = [("ok", Value::Bool(true)), ("tool", s(name))];
    (obj(head.into_iter().chain(facts).collect()).to_json(), false)
}

/// The world for the model, as it also stands before each of its turns.
pub fn context(world: &WorldSnapshot) -> Value {
    to_llm_context(world.entities.iter().flatten(), &world.stance, world.at, world.cliff, world.obstacle)
}

/// Why the duck must not walk by itself now.
fn refusal(now: &Now) -> Option<&'static str> {
    let duck = now.duck;
    Some(match () {
        _ if now.stopped || duck.operator_stop != OperatorStop::None => STOPPED,
        _ if duck.source == DuckSource::LiveLink && !duck.connected => "no robot is connected",
        _ if now.paused => "the simulator is paused; the operator can start it again",
        _ if now.hands => "the operator is driving",
        _ if duck.picked_up => "the duck is held in a hand",
        _ if duck.fallen => "the duck has fallen",
        _ if !duck.link_poses.iter().all(|pose| pose.pos.iter().chain(&pose.quat).all(|v| v.is_finite())) => "the duck does not tell how it stands",
        _ if !duck.mode.is_balancing() => "the duck is not standing; the operator must press Init, then Enable",
        _ => return None,
    })
}

/// Why the world's word does not count for the duck now.
fn silence(now: &Now, world: &WorldSnapshot) -> Option<&'static str> {
    if (world.source, world.session) != (now.duck.source, now.duck.session) {
        return Some("the map is of another duck, or from before this one was away");
    }
    // What is not finite, or from later than now, is no news either.
    let is_news = now.at.is_finite() && world.at.is_finite() && (0. ..=QUIET).contains(&(now.at - world.at));
    (!is_news).then_some("the map of the room does not follow the duck")
}

impl WorldTools {
    /// Takes a call of this module's tools. The answer, if it is there at once; else [`Self::tick`] has it later.
    pub fn call(&mut self, name: &str, args: &[(String, String)], now: &Now, world: &WorldSnapshot, orders: &mut Vec<Order>, acts: &mut Vec<Act>) -> Option<Reply> {
        let Some(call) = WorldCall::read(name, args) else { return Some(failed(name, "there is no such tool")) };
        let Some((name, ..)) = TOOLS.iter().find(|(tool, ..)| *tool == name) else { return None };
        let errand = match call {
            Err(why) => return Some(failed(name, &why)),
            Ok(WorldCall::Summary) => {
                let silent: Vec<_> = Lane::ALL.iter().filter(|(lane, _)| world.answered >> *lane as usize & 1 == 0).map(|(_, name)| s(*name)).collect();
                return Some(done(name, vec![("world", context(world)), ("voxels", Value::Int(world.voxels.into())), ("models_not_answering", Value::Arr(silent))]));
            }
            Ok(WorldCall::Do(errand)) => errand,
        };
        if let Some(why) = refusal(now).or_else(|| silence(now, world)) {
            return Some(failed(name, why));
        }
        self.halt(orders, acts);
        self.number = self.number.wrapping_add(1).max(1);
        orders.push(Order::Begin(self.number, errand));
        let is_answered = errand == Errand::FollowPerson;
        self.running = Some(Running {
            name, errand, number: self.number, began: now.at, duck: (now.duck.source, now.duck.session), is_answered,
            driven: f64::NEG_INFINITY, turned: f64::NEG_INFINITY, head: [f32::INFINITY; 4],
        });
        is_answered.then(|| done(name, vec![("following", Value::Bool(true)), ("sees_person", Value::Bool(world.entities.iter().flatten().any(|entity| entity.kind == super::entities::EntityKind::Person)))]))
    }

    /// Whether the duck walks for one of these tools.
    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// Ends what goes on, and the walk with it.
    pub fn halt(&mut self, orders: &mut Vec<Order>, acts: &mut Vec<Act>) {
        if self.running.take().is_some() {
            orders.push(Order::Halt);
            acts.push(stand_still());
        }
    }

    /// Hands the world's steering to the duck. The answer of the call, once it is over.
    pub fn tick(&mut self, now: &Now, world: &WorldSnapshot, orders: &mut Vec<Order>, acts: &mut Vec<Act>) -> Option<Reply> {
        let running = self.running.as_mut()?;
        let (name, is_answered) = (running.name, running.is_answered);
        let steering = &world.steering;
        let is_number = steering.drive.iter().chain(steering.head.iter().flatten()).all(|v| v.is_finite());
        let why = refusal(now)
            .or((running.duck != (now.duck.source, now.duck.session)).then_some("the robot was away meanwhile; ask for it anew"))
            .or_else(|| silence(now, world))
            .or((!is_number).then_some("the map of the room gave no way to go"))
            .or((!is_answered && now.at - running.began > LONGEST).then_some("it took too long"));
        if let Some(why) = why {
            self.running = None;
            orders.push(Order::Halt);
            // Not while the operator drives: their stick has replaced this one.
            if !now.hands {
                acts.push(stand_still());
            }
            return (!is_answered).then(|| failed(name, why));
        }
        // The world's thread has not begun yet.
        if world.errand != running.number || world.steering.phase == Phase::Idle && world.steering.outcome.is_none() {
            return None;
        }
        let session = running.duck.1;
        if let Some(head) = steering.head {
            let off = head.iter().zip(running.head).any(|(new, old)| (new - old).abs() > HEAD_OFF);
            if off && (now.at - running.turned >= HEAD_EVERY || steering.outcome.is_some()) {
                (running.head, running.turned) = (head, now.at);
                acts.push(Act::Send(UiCmd::Scoped(session, Motion::Head(head))));
            }
        }
        let Some(outcome) = steering.outcome else {
            if now.at - running.driven >= DRIVE_EVERY {
                running.driven = now.at;
                // A real one can fall off a table, whoever asks it to walk.
                let most = if running.duck.0 == DuckSource::LiveLink { LIVE_WALK_MOST } else { [f32::INFINITY; 3] };
                let drive = std::array::from_fn(|axis| steering.drive[axis].clamp(-most[axis], most[axis]));
                acts.push(Act::Send(UiCmd::Drive(Stick::now(drive, session))));
            }
            return None;
        };
        let errand = running.errand;
        self.running = None;
        acts.push(stand_still());
        acts.extend(steering.skill.map(|skill| Act::Send(UiCmd::Scoped(session, Motion::Skill(skill)))));
        (!is_answered).then(|| ended(name, errand, outcome, world))
    }
}

/// The model's answer for how an errand ended.
fn ended(name: &str, errand: Errand, outcome: Outcome, world: &WorldSnapshot) -> Reply {
    let told = |entity: Option<&WorldEntity>| entity.map_or(Value::Null, |entity| describe(entity, &world.stance, world.at));
    let find = |words: &str| world.entities.iter().flatten().find(|entity| entity.fits(words));
    let thing = match errand {
        Errand::ApproachPerson | Errand::FollowPerson => find("person"),
        Errand::AlignAndKickBall(label) | Errand::GoTo(label) | Errand::Find(label) => find(label.as_str()),
        Errand::Scan => None,
    };
    let why = match outcome {
        Outcome::Arrived => return done(name, vec![("arrived", told(thing))]),
        Outcome::Found => return done(name, vec![("found", told(thing))]),
        Outcome::Scanned => return done(name, vec![("world", context(world))]),
        Outcome::Kicked(skill) => return done(name, vec![("kicked", told(thing)), ("with", s(crate::skill_name(skill)))]),
        Outcome::Lost if thing.is_some() => "it is not where it was any more",
        Outcome::Lost => "looked around and did not find it",
        Outcome::Blocked => "there is no safe way there",
        Outcome::NoFloor => "the floor ahead cannot be seen, so it is not safe to go on",
        Outcome::Misaligned => "could not get into place for the kick",
    };
    failed(name, why)
}

#[cfg(test)]
mod tests {
    use super::super::costmap::Steering;
    use super::*;
    use crate::daemon::tof::HEAD_LINK;
    use crate::link::SkillRequest;
    use crate::types::DuckSnapshot;
    use fab_microduck::behavior::DuckMode;
    use makepad_strict_json::parse;

    fn args(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
    }

    fn standing(source: DuckSource) -> DuckSnapshot {
        let mut duck = DuckSnapshot::new(source);
        (duck.mode, duck.connected, duck.session) = (DuckMode::Stand, true, 3);
        duck
    }

    fn now(at: f64, duck: &DuckSnapshot) -> Now<'_> {
        Now { at, duck, stopped: false, paused: false, hands: false, sees: true, mute: None }
    }

    fn world(at: f64, errand: u32, steering: Steering) -> WorldSnapshot {
        WorldSnapshot { at, errand, steering, source: DuckSource::LiveLink, session: 3, ..WorldSnapshot::default() }
    }

    const WALKS: Steering = Steering { drive: [0.15, 0., 0.2], head: Some([0., 0.1, 0., 0.]), skill: None, phase: Phase::Walk, outcome: None };

    #[test]
    fn calls_are_read_and_the_schemas_are_json() {
        let read = |name: &str, pairs: &[(&str, &str)]| WorldCall::read(name, &args(pairs)).unwrap();
        for (name, pairs, call) in [
            ("scan_surroundings", vec![], WorldCall::Do(Errand::Scan)),
            ("find_object", vec![("query", "The Red Ball")], WorldCall::Do(Errand::Find(Label::of("red ball")))),
            ("walk_to_object", vec![("object", "#12")], WorldCall::Do(Errand::GoTo(Label::of("12")))),
            ("come_over", vec![], WorldCall::Do(Errand::ApproachPerson)),
            ("follow_me", vec![], WorldCall::Do(Errand::FollowPerson)),
            ("kick_ball", vec![("ball", "red")], WorldCall::Do(Errand::AlignAndKickBall(Label::of("red ball")))),
            ("kick_ball", vec![], WorldCall::Do(Errand::AlignAndKickBall(Label::of("ball")))),
            ("world_summary", vec![], WorldCall::Summary),
        ] {
            assert_eq!(read(name, &pairs), Ok(call), "{name}");
        }
        assert!(WorldCall::read("walk", &[]).is_none());
        for (name, pairs) in [("find_object", &[][..]), ("find_object", &[("query", " ?! ")]), ("come_over", &[("x", "1")]), ("kick_ball", &[("ball", "a"), ("ball", "b")])] {
            assert!(read(name, pairs).is_err(), "{name}");
        }
        for spec in specs() {
            let schema = parse(spec.parameters.as_bytes()).unwrap();
            assert_eq!(schema.get("type"), Some(&s("object")), "{}", spec.name);
        }
    }

    #[test]
    fn an_errand_drives_the_duck_and_tells_how_it_ended() {
        let duck = standing(DuckSource::LiveLink);
        let (mut tools, mut orders, mut acts) = (WorldTools::default(), vec![], vec![]);
        assert_eq!(tools.call("kick_ball", &[], &now(0., &duck), &world(0., 0, Steering::default()), &mut orders, &mut acts), None);
        assert_eq!(orders, [Order::Begin(1, Errand::AlignAndKickBall(Label::of("ball")))]);
        // The steering of an errand before this one is not its own.
        assert_eq!(tools.tick(&now(0.02, &duck), &world(0.02, 0, WALKS), &mut orders, &mut acts), None);
        assert!(acts.is_empty());
        for i in 1..=50 {
            let at = f64::from(i) * 0.02;
            assert_eq!(tools.tick(&now(at, &duck), &world(at, 1, WALKS), &mut orders, &mut acts), None);
        }
        let drives = acts.iter().filter(|act| matches!(act, Act::Send(UiCmd::Drive(stick)) if stick.speeds == WALKS.drive && stick.session == 3)).count();
        assert!((16..=21).contains(&drives), "{drives}");
        assert_eq!(acts.len(), drives + 1, "the head turns once: {acts:?}");
        acts.clear();
        let kick = Steering { skill: Some(SkillRequest::KickLeft), phase: Phase::Kick, outcome: Some(Outcome::Kicked(SkillRequest::KickLeft)), ..Steering::default() };
        let (reply, is_error) = tools.tick(&now(1.1, &duck), &world(1.1, 1, kick), &mut orders, &mut acts).unwrap();
        assert!(!is_error && reply.contains("left kick"), "{reply}");
        assert!(matches!(acts[..], [Act::Send(UiCmd::Drive(stick)), Act::Send(UiCmd::Scoped(3, Motion::Skill(SkillRequest::KickLeft)))] if stick.speeds == [0.; 3]), "{acts:?}");
        assert!(!tools.is_busy());
    }

    #[test]
    fn whatever_forbids_it_ends_it_and_nothing_moves_after() {
        let duck = standing(DuckSource::LiveLink);
        let with = |change: fn(&mut DuckSnapshot)| {
            let mut duck = duck;
            change(&mut duck);
            duck
        };
        let ducks = [with(|duck| duck.operator_stop = OperatorStop::Unsent), with(|duck| duck.connected = false), with(|duck| duck.picked_up = true), with(|duck| duck.session = 4), with(|duck| duck.mode = DuckMode::Limp),
            with(|duck| duck.source = DuckSource::Sim), with(|duck| duck.fallen = true), with(|duck| duck.link_poses[HEAD_LINK].pos[1] = f64::NAN)];
        let mut cases: Vec<(Now, f64)> = ducks.iter().map(|duck| (now(1., duck), 1.)).collect();
        cases.push((Now { stopped: true, ..now(1., &duck) }, 1.));
        cases.push((now(1., &duck), 0.5));
        cases.push((now(1., &duck), f64::NAN));
        for (i, (now_, world_at)) in cases.iter().enumerate() {
            for name in ["come_over", "follow_me"] {
                let (mut tools, mut orders, mut acts) = (WorldTools::default(), vec![], vec![]);
                let answer = tools.call(name, &[], &now(0., &duck), &world(0., 0, Steering::default()), &mut orders, &mut acts);
                assert_eq!(answer.is_some(), name == "follow_me");
                let reply = tools.tick(now_, &world(*world_at, 1, WALKS), &mut orders, &mut acts);
                assert_eq!(reply.is_some_and(|(_, is_error)| is_error), name == "come_over", "case {i}");
                assert!(matches!(acts[..], [Act::Send(UiCmd::Drive(stick))] if stick.speeds == [0.; 3]), "case {i}: {acts:?}");
                assert_eq!(orders.last(), Some(&Order::Halt));
                assert_eq!(tools.tick(&now(1., &duck), &world(1., 1, WALKS), &mut orders, &mut acts), None);
                assert_eq!(acts.len(), 1);
            }
        }
        // Nor does one walk by the map of another duck, or by numbers that are none.
        let before = WorldSnapshot { session: 2, ..world(1., 1, WALKS) };
        let sim = WorldSnapshot { source: DuckSource::Sim, ..world(1., 1, WALKS) };
        let lost = world(1., 1, Steering { drive: [f32::NAN, 0., 0.], ..WALKS });
        // Nor by news from a clock that is ahead, or has none of the time.
        let [ahead, never] = [1.1, f64::INFINITY].map(|at| world(at, 1, WALKS));
        for told in [before, sim, lost, ahead, never] {
            let (mut tools, mut orders, mut acts) = (WorldTools::default(), vec![], vec![]);
            assert_eq!(tools.call("come_over", &[], &now(0., &duck), &world(0., 0, Steering::default()), &mut orders, &mut acts), None);
            assert!(tools.tick(&now(1., &duck), &told, &mut orders, &mut acts).is_some_and(|(_, is_error)| is_error));
            assert!(matches!(acts[..], [Act::Send(UiCmd::Drive(stick))] if stick.speeds == [0.; 3]), "{acts:?}");
            assert!(told.steering.drive[0].is_nan() || tools.call("come_over", &[], &now(1., &duck), &told, &mut orders, &mut acts).is_some_and(|(_, is_error)| is_error));
        }
        for at in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(silence(&now(at, &duck), &world(at, 1, WALKS)).is_some() && silence(&now(at, &duck), &world(1., 1, WALKS)).is_some());
        }
        assert!(silence(&now(1., &duck), &world(1., 1, WALKS)).is_none() && silence(&now(1.3, &duck), &world(1., 1, WALKS)).is_none());
        // A real one is never asked for more than its most.
        let (mut tools, mut orders, mut acts) = (WorldTools::default(), vec![], vec![]);
        tools.call("come_over", &[], &now(0., &duck), &world(0., 0, Steering::default()), &mut orders, &mut acts);
        tools.tick(&now(0.1, &duck), &world(0.1, 1, Steering { drive: [9., -9., 9.], head: None, ..WALKS }), &mut orders, &mut acts);
        assert!(matches!(acts[..], [Act::Send(UiCmd::Drive(stick))] if stick.speeds == [LIVE_WALK_MOST[0], -LIVE_WALK_MOST[1], LIVE_WALK_MOST[2]]), "{acts:?}");
        // And none begins.
        let (mut tools, mut orders, mut acts) = (WorldTools::default(), vec![], vec![]);
        let (reply, is_error) = tools.call("come_over", &[], &Now { stopped: true, ..now(0., &duck) }, &world(0., 0, WALKS), &mut orders, &mut acts).unwrap();
        assert!(is_error && reply.contains(STOPPED) && orders.is_empty() && acts.is_empty());
    }
}
