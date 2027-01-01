use super::frontiers::{FrontierTarget, Frontiers};
use super::*;
use crate::scene::Picture;
use crate::test_alloc::measured;
use makepad_strict_json::parse;
use std::sync::atomic::{AtomicUsize, Ordering};

fn mind() -> Mind {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    Mind::new(std::env::temp_dir().join(format!("duck-mind-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
}

fn args(of: &[(&str, &str)]) -> Args {
    of.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn duck() -> DuckSnapshot {
    DuckSnapshot { mode: fab_microduck::behavior::DuckMode::Stand, connected: true, ..DuckSnapshot::new(DuckSource::Sim) }
}

fn now(at: f64, duck: &DuckSnapshot) -> Now<'_> {
    Now { at, duck, stopped: false, paused: false, hands: false, sees: true, mute: None, docked: false }
}

fn publish(mind: &mut Mind, now: &Now, world: &WorldSnapshot) {
    let trackers = Trackers { ball: true, person: true };
    mind.publish(now, Surroundings { world: Some(world), places: &mut [("desk", [1., 0.5], true)].into_iter(), idle: if now.docked { Idle::HeadOnly } else { Idle::Full }, may_walk: true, trackers });
}

/// One that an agent is let into at 0 s, with a duck that stands in its room.
fn let_in() -> Mind {
    let mut mind = mind();
    mind.choose(MindMode::EmbodiedAgent, 0.);
    publish(&mut mind, &now(0., &duck()), &WorldSnapshot::default());
    mind
}

fn read(answer: &Answer) -> Value {
    parse(answer.as_ref().unwrap().as_bytes()).unwrap()
}

/// Whether it was accepted, and its number or why not.
fn act(mind: &mut Mind, of: &[(&str, &str)], at: f64) -> Result<i64, String> {
    let told = read(&mind.act(args(of), at));
    match (told.get("skill_id"), told.get("refused_reason")) {
        (Some(Value::Int(id)), _) => Ok(*id),
        (_, Some(Value::Str(why))) => Err(why.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn nothing_is_told_or_done_until_the_operator_lets_an_agent_in() {
    let mut mind = mind();
    publish(&mut mind, &now(0., &duck()), &WorldSnapshot::default());
    let refused: Answer = Err(NOT_ENABLED.into());
    for mode in [MindMode::default(), MindMode::LocalDeep26B] {
        mind.choose(mode, 0.);
        assert_eq!((mind.perceive_now(vec![], 1.), mind.act(args(&[("op", "stop")]), 1.), mind.event_now(vec![], 1.)), (refused.clone(), refused.clone(), refused.clone()));
        for tool in ["perceive", "act", "wait_event"] {
            mind.ask("1", tool, args(&[("op", "stop")][..usize::from(tool == "act")]), 1.);
        }
        assert_eq!(mind.take_answers(), vec![("1".to_string(), refused.clone()); 3]);
        mind.hear("Hello", None, false, 1.);
        mind.answer_waiting(2.);
        assert!(!mind.wants_picture() && mind.place_picture().is_none() && mind.orders.is_empty() && mind.heard.is_empty() && mind.events.after(0).is_none());
    }
    assert_eq!(MindMode::default(), MindMode::LocalFast);
}

#[test]
fn one_agent_has_the_duck_for_as_long_as_it_goes_on_asking() {
    let mut mind = let_in();
    let asks = |mind: &mut Mind, who: &str, at: f64| mind.event_now(args(&[("agent", who), ("include_image", "false")]), at).map(|_| ());
    assert_eq!((asks(&mut mind, "a", 50.), asks(&mut mind, "b", 51.)), (Ok(()), Err("another agent holds the duck".into())));
    assert!(mind.act(args(&[("op", "stop"), ("agent", "b")]), 52.).is_err() && !mind.is_acting());
    // What the other one asked has not made it longer.
    assert_eq!((mind.lease_left(52.), mind.is_over(109.9), mind.is_over(110.)), (Some(58.), false, true));
    assert_eq!((asks(&mut mind, "a", 109.), asks(&mut mind, "a", 168.)), (Ok(()), Ok(())));
    // Too late, also before a frame has noticed; and nobody comes in again by asking.
    assert_eq!(asks(&mut mind, "a", 228.), Err(NOT_ENABLED.into()));
    let local = mind.local();
    mind.choose(local, 228.);
    assert_eq!((mind.mode(), asks(&mut mind, "a", 229.)), (MindMode::LocalFast, Err(NOT_ENABLED.into())));
    // The next one may have another name, and the local mind that was chosen before comes back.
    mind.choose(MindMode::LocalDeep26B, 230.);
    mind.choose(MindMode::EmbodiedAgent, 230.);
    assert_eq!((asks(&mut mind, "b", 231.), mind.local()), (Ok(()), MindMode::LocalDeep26B));
}

#[test]
fn what_the_operator_forbids_is_refused_to_an_agent_with_the_reason() {
    let mut mind = let_in();
    let duck = duck();
    let walks: [&[(&str, &str)]; 6] = [&[("op", "go_to"), ("place", "desk")], &[("op", "go_to"), ("x", "1"), ("y", "0")], &[("op", "explore_frontier")], &[("op", "scan_room")], &[("op", "follow"), ("target", "person")], &[("op", "kick")]];
    let (look, speak) = ([("op", "look_at"), ("yaw_rad", "0.3")], [("op", "speak"), ("text", "Hi")]);
    for (i, walk) in walks.iter().enumerate() {
        assert_eq!(act(&mut mind, walk, 1.), Ok(i as i64 + 1), "{walk:?}");
    }
    mind.drop_skills("", 1.);
    // On a desk only its head moves.
    publish(&mut mind, &Now { docked: true, ..now(2., &duck) }, &WorldSnapshot::default());
    assert!(walks.iter().all(|walk| act(&mut mind, walk, 2.).is_err()) && act(&mut mind, &look, 2.).is_ok() && act(&mut mind, &speak, 2.).is_ok());
    assert!(act(&mut mind, &[("op", "emote"), ("kind", "dance")], 2.).is_ok(), "with its head");
    mind.drop_skills("", 2.);
    // The button counts before any frame tells of it, and then as long as it holds.
    publish(&mut mind, &now(3., &duck), &WorldSnapshot::default());
    mind.on_estop(3.);
    for at in [3., 4.] {
        assert!(walks.iter().chain([&&look[..]]).all(|walk| act(&mut mind, walk, at).is_err()), "{at}");
        publish(&mut mind, &Now { stopped: true, ..now(at, &duck) }, &WorldSnapshot::default());
    }
    assert!(act(&mut mind, &[("op", "stop")], 4.).is_ok());
    assert_eq!(mind.events.events.iter().filter(|event| event.kind == "estop").count(), 1);
    // Held in a hand, or where somebody has just said stop.
    publish(&mut mind, &now(5., &DuckSnapshot { picked_up: true, ..duck }), &WorldSnapshot::default());
    assert!(act(&mut mind, walks[0], 5.).is_err());
    publish(&mut mind, &now(6., &duck), &WorldSnapshot::default());
    mind.hear("Stop!", Some("Mia"), true, 6.);
    assert!(act(&mut mind, walks[0], 7.).is_err() && act(&mut mind, walks[0], 6. + STOP_HOLDS).is_ok());
    // "Click to Go" is off.
    mind.view.may_walk = false;
    assert!(walks.iter().all(|walk| act(&mut mind, walk, 20.).unwrap_err().contains("Click to Go")));
}

#[test]
fn a_request_for_an_event_holds_nobody_up_and_is_answered_when_it_comes() {
    let mut mind = let_in();
    let duck = duck();
    for (id, after) in [("a", "0"), ("b", "1")] {
        mind.ask(id, "wait_event", args(&[("after_seq", after), ("timeout_ms", "5000"), ("include_image", "false")]), 1.);
    }
    for frame in 0..60 {
        assert_eq!(measured(|| mind.answer_waiting(1. + f64::from(frame) / 60.)), 0);
    }
    assert!(mind.take_answers().is_empty());
    let pending = read(&mind.event_now(args(&[("include_image", "false")]), 2.));
    assert_eq!((pending.get("pending"), pending.get("event")), (Some(&Value::Bool(true)), Some(&Value::Null)));
    publish(&mut mind, &now(2.5, &DuckSnapshot { picked_up: true, ..duck }), &WorldSnapshot::default());
    mind.answer_waiting(2.5);
    let answers = mind.take_answers();
    assert_eq!(answers.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["a"], "the other one knows of it");
    let told = read(&answers[0].1);
    assert_eq!(told.get("event").and_then(|event| event.get("kind")), Some(&s("picked_up")));
    assert_eq!(told.get("perceive").and_then(|packet| packet.get("pose")).and_then(|pose| pose.get("is_held")), Some(&Value::Bool(true)));
    // The other one's time is over.
    mind.answer_waiting(6.);
    let answers = mind.take_answers();
    assert!(answers[0].0 == "b" && read(&answers[0].1).get("event") == Some(&Value::Null));
    // Who was let go hears so, and who has left is not answered.
    for id in ["c", "d"] {
        mind.ask(id, "wait_event", vec![], 7.);
    }
    mind.forget_call("c");
    mind.choose(MindMode::LocalFast, 7.);
    assert_eq!(mind.take_answers(), [("d".to_string(), Err(NOT_ENABLED.into()))]);
}

/// The app's part: takes the picture and writes it, here at once.
fn take_picture(mind: &mut Mind) {
    assert!(mind.wants_picture());
    let Shot::Wanted(at) = mind.shot else { panic!() };
    mind.picture_is_coming();
    let (slot, wide) = mind.place_picture().unwrap();
    let (seq, path) = (slot.seq, slot.write(Picture { width: 64, height: 48, rgba: vec![200; 64 * 48 * 4] }, wide).unwrap());
    (mind.shot, mind.frame) = (Shot::None, Some(Frame { seq, path, at }));
}

#[test]
fn a_picture_is_taken_only_for_an_agent_that_asks_and_is_gone_with_it() {
    let mut mind = let_in();
    let path = |packet: &Value| match packet.get("image_path") {
        Some(Value::Str(path)) => Some(PathBuf::from(path)),
        _ => None,
    };
    assert!(!mind.wants_picture());
    assert_eq!(path(&read(&mind.perceive_now(args(&[("include_image", "false")]), 1.))), None);
    assert!(!mind.wants_picture());
    // At once there is none; it comes with the next answer, and is no older than the first request.
    assert_eq!(path(&read(&mind.perceive_now(vec![], 1.))), None);
    take_picture(&mut mind);
    let first = path(&read(&mind.perceive_now(vec![], 2.))).unwrap();
    assert!(first.is_file());
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&first).unwrap().permissions()) & 0o777, 0o600);
    // A request that waits gets a new one.
    mind.ask("a", "perceive", vec![], 3.);
    mind.answer_waiting(3.);
    assert!(mind.take_answers().is_empty());
    take_picture(&mut mind);
    mind.answer_waiting(3.1);
    let second = path(&read(&mind.take_answers()[0].1)).unwrap();
    assert!(second != first && second.is_file());
    // Vision is switched off: the pictures go, and none is taken.
    mind.let_see(false);
    assert!(!first.exists() && !second.exists());
    assert!(path(&read(&mind.perceive_now(vec![], 4.))).is_none() && !mind.wants_picture());
    mind.let_see(true);
    mind.perceive_now(vec![], 5.).unwrap();
    take_picture(&mut mind);
    let third = mind.frame.clone().unwrap().path;
    // One is under way when the agent goes.
    mind.ask("b", "perceive", vec![], 6.);
    mind.answer_waiting(6.);
    mind.picture_is_coming();
    mind.choose(MindMode::LocalFast, 6.);
    assert!(!third.exists() && mind.place_picture().is_none() && mind.frame.is_none());
    std::fs::remove_dir(mind.ring.dir()).unwrap();
}

#[test]
fn the_large_local_model_plans_by_the_same_packet_without_pictures_or_an_agents_things() {
    let mut mind = mind();
    let world = WorldSnapshot { frontiers: Frontiers { explored_m2: 3., targets: std::array::from_fn(|i| (i == 0).then_some(FrontierTarget { x: 1., y: 0.5, dist_m: 1.2, gain_score: 0.8 })) }, ..WorldSnapshot::default() };
    publish(&mut mind, &now(1., &duck()), &world);
    assert_eq!(mind.packet_for_planner(1.), None, "the quick one has its short summary");
    mind.choose(MindMode::LocalDeep26B, 1.);
    let local = parse(mind.packet_for_planner(1.).unwrap().as_bytes()).unwrap();
    mind.choose(MindMode::EmbodiedAgent, 1.);
    let agents = read(&mind.perceive_now(args(&[("include_image", "false")]), 1.));
    assert_eq!(mind.packet_for_planner(1.), None, "while an agent is there, nobody here plans");
    for part in ["pose", "world", "freedom", "can_walk", "cannot_walk_because", "is_live_robot"] {
        assert!(local.get(part).is_some() && local.get(part) == agents.get(part), "{part}");
    }
    assert!(["heard", "image_path", "active_skill", "event_seq"].iter().all(|part| local.get(part).is_none()));
    let Some(Value::Arr(targets)) = local.get("world").and_then(|world| world.get("frontier_targets")) else { panic!("{local:?}") };
    assert_eq!((targets.len(), targets[0].get("dist_m")), (1, Some(&Value::F64(1.2))));
}

#[test]
fn events_keep_their_numbers_and_what_was_missed_is_told() {
    let mut mind = let_in();
    (0..EVENTS as u64 + 10).for_each(|i| mind.events.push("speech_heard", i.to_string(), None, 1.));
    let told = mind.events.tell(0, 2.).unwrap();
    assert_eq!((told.get("seq"), told.get("missed")), (Some(&Value::Int(11)), Some(&Value::Int(10))));
    let last = mind.events.last;
    mind.choose(MindMode::EmbodiedAgent, 3.);
    assert_eq!((mind.events.last, mind.events.after(0)), (last, None), "what one agent was told is not for the next");
    mind.events.push("estop", String::new(), None, 4.);
    assert_eq!(mind.events.tell(0, 4.).unwrap().get("missed"), Some(&Value::Int(0)));
}
