//! Who thinks for the duck, seen from the brain: what an agent may have it do, and what the two local models share.
use super::room::{Places, Room};
use super::tests::{brain, call, done, now, Script, Told};
use super::*;
use crate::companion::host::Idle;
use crate::companion::play_modes::Play;
use crate::embodied::act::Args;
use crate::embodied::{Mind, NOT_ENABLED};
use crate::types::Motion;
use crate::world::{World, WorldSnapshot};
use voice::{Clip, Source};

fn act(brain: &Brain, of: &[(&str, &str)], at: f64) -> Result<String, String> {
    let args: Args = of.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    brain.mind.borrow_mut().act(args, at)
}

fn is_accepted(told: Result<String, String>) -> bool {
    told.unwrap().contains("\"accepted\":true")
}

/// A brain with an agent in it, in a room, with somebody to follow; the frame at 1 s has passed.
fn with_agent() -> (Brain, Script, DuckSnapshot, Voice) {
    let (mut brain, script, duck, mut voice) = brain();
    brain.mind = std::rc::Rc::new(std::cell::RefCell::new(Mind::new(std::env::temp_dir().join(format!("duck-no-mind-{}", std::process::id())))));
    let (world, mut tells, _orders) = World::detached();
    tells.publish(WorldSnapshot { at: 1., source: DuckSource::Sim, ..WorldSnapshot::default() });
    brain.room = Some(Room::new(world, Places::default()));
    (brain.viewer, brain.may_walk, brain.companion.idle) = (Some([1., 0., 1.]), true, Idle::Full);
    brain.follow(&duck, None);
    brain.choose_mind(MindMode::EmbodiedAgent, 1., None);
    brain.tick(&now(1., &duck), &mut voice);
    brain.acts.clear();
    (brain, script, duck, voice)
}

fn event(brain: &Brain, after: u64) -> Option<(&'static str, String)> {
    brain.mind.borrow().event_after(after).map(|event| (event.kind, event.what.clone()))
}

fn moves(brain: &Brain) -> bool {
    brain.acts.iter().any(|act| matches!(act, Act::Send(command) if crate::leaves_desk(*command)))
}

#[test]
fn an_agents_wishes_go_through_the_hands_of_the_local_model() {
    let (mut brain, script, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, &[("op", "look_at"), ("yaw_rad", "0.4")], 1.1)));
    for frame in 0..60 {
        brain.tick(&now(1.1 + f64::from(frame) / 60., &duck), &mut voice);
    }
    assert!(brain.acts.iter().any(|act| matches!(act, Act::Send(command) if matches!(command.unscoped(), UiCmd::Head([_, _, yaw, _]) if (yaw - 0.4).abs() < 1e-3))), "{:?}", brain.acts);
    assert_eq!(event(&brain, 0), Some(("skill_finished", "look_at".into())));
    // To follow goes on until it is stopped, and that ends well.
    assert!(is_accepted(act(&brain, &[("op", "follow"), ("target", "person")], 2.2)));
    for frame in 0..60 {
        brain.tick(&now(2.2 + f64::from(frame) / 60., &duck), &mut voice);
    }
    assert!(brain.companion.engine.playing() == Some(Play::FollowMe) && brain.is_busy() && event(&brain, 1).is_none(), "{:?}", event(&brain, 1));
    assert!(is_accepted(act(&brain, &[("op", "stop")], 3.3)));
    for frame in 0..30 {
        brain.tick(&now(3.3 + f64::from(frame) / 60., &duck), &mut voice);
    }
    assert!(brain.companion.engine.playing().is_none() && !brain.is_busy());
    let ends: Vec<_> = (1..3).filter_map(|after| event(&brain, after)).collect();
    assert!(ends.iter().any(|(kind, what)| *kind == "skill_blocked" && what.starts_with("follow")) && ends.contains(&("skill_finished", "stop".into())), "{ends:?}");
    assert!(script.told().is_empty(), "no model here is asked for that");
}

#[test]
fn what_is_said_is_the_agents_but_a_stop_is_everybodys() {
    let (mut brain, script, duck, mut voice) = with_agent();
    let clip = || Clip { source: Source::Room, ..Clip::default() };
    assert!(is_accepted(act(&brain, &[("op", "follow"), ("target", "person")], 1.1)));
    (0..30).for_each(|frame| brain.tick(&now(1.1 + f64::from(frame) / 60., &duck), &mut voice));
    assert!(!brain.hear("Hey Elvis, turn off the lights", clip(), &mut voice) && !brain.hear("And dance!", clip(), &mut voice));
    assert_eq!(brain.companion.engine.playing(), Some(Play::FollowMe), "what it does is for the agent to change");
    assert_eq!(event(&brain, 0).map(|(kind, _)| kind), Some("speech_heard"));
    brain.hear("Elvis, stop!", clip(), &mut voice);
    assert!(brain.companion.engine.playing().is_none() && !brain.mind.borrow().is_acting());
    brain.tick(&now(1.7, &duck), &mut voice);
    assert!(!is_accepted(act(&brain, &[("op", "follow"), ("target", "person")], 1.8)), "not right away");
    assert!(script.told().is_empty());
}

#[test]
fn neither_the_button_nor_the_desk_is_passed_by_an_agent() {
    let walk: &[(&str, &str)] = &[("op", "go_to"), ("x", "0.5"), ("y", "0")];
    let (mut brain, _, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, walk, 1.1)));
    brain.tick(&now(1.1, &duck), &mut voice);
    let walks = |brain: &Brain| brain.room.as_ref().unwrap().is_busy();
    assert!(walks(&brain));
    brain.on_estop(Some(&mut voice));
    assert!(!walks(&brain) && !brain.mind.borrow().is_acting() && !is_accepted(act(&brain, walk, 1.5)));
    brain.acts.clear();
    for frame in 0..30 {
        brain.tick(&Now { stopped: true, ..now(1.5 + f64::from(frame) / 60., &duck) }, &mut voice);
        assert!(!is_accepted(act(&brain, walk, 1.5)) && !moves(&brain), "{:?}", brain.acts);
    }
    // Accepted, and the operator puts it on a desk before the next frame.
    let (mut brain, _, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, walk, 1.1)));
    brain.companion.idle = Idle::HeadOnly;
    brain.tick(&now(1.1, &duck), &mut voice);
    assert!(!walks(&brain) && !moves(&brain) && event(&brain, 0).is_some_and(|(kind, _)| kind == "skill_blocked"), "{:?}", brain.acts);
    assert!(!is_accepted(act(&brain, walk, 1.2)) && is_accepted(act(&brain, &[("op", "look_at"), ("yaw_rad", "0.2")], 1.2)));
}

#[test]
fn an_agent_that_has_gone_leaves_a_duck_that_stands_still() {
    let (mut brain, _, duck, mut voice) = with_agent();
    brain.choose_mind(MindMode::LocalDeep26B, 1., None);
    brain.choose_mind(MindMode::EmbodiedAgent, 1., None);
    brain.tick(&now(1., &duck), &mut voice);
    assert!(is_accepted(act(&brain, &[("op", "go_to"), ("x", "0.5"), ("y", "0")], 1.)));
    brain.tick(&now(1.1, &duck), &mut voice);
    let walks = |brain: &Brain| brain.room.as_ref().unwrap().is_busy();
    assert!(walks(&brain) && brain.mind.borrow().is_acting() && !brain.mind.borrow().is_over(60.9));
    brain.acts.clear();
    // Nothing was asked for since: the frame in which its time is over stops the walk.
    brain.tick(&now(61., &duck), &mut voice);
    assert_eq!((brain.mind.borrow().mode(), walks(&brain), brain.mind.borrow().is_acting()), (MindMode::LocalDeep26B, false, false));
    assert!(brain.acts.iter().any(tools::stands_still), "{:?}", brain.acts);
    assert_eq!(act(&brain, &[("op", "scan_room")], 61.), Err(NOT_ENABLED.into()));
}

#[test]
fn a_duck_that_was_away_comes_back_with_its_local_mind() {
    let (mut brain, _, mut duck, mut voice) = with_agent();
    (duck.source, duck.session) = (DuckSource::LiveLink, 1);
    brain.follow(&duck, Some(&mut voice));
    assert_eq!(brain.mind.borrow().mode(), MindMode::LocalFast, "it was let into the other duck");
    brain.choose_mind(MindMode::EmbodiedAgent, 2., None);
    brain.follow(&duck, Some(&mut voice));
    assert!(brain.mind.borrow().is_agent());
    // So soon that nobody saw it away.
    duck.session = 2;
    brain.follow(&duck, Some(&mut voice));
    assert_eq!(brain.mind.borrow().mode(), MindMode::LocalFast);
    brain.choose_mind(MindMode::EmbodiedAgent, 3., None);
    brain.shut_down();
    assert!(!brain.mind.borrow().is_agent() && act(&brain, &[("op", "stop")], 3.).is_err());
    assert_eq!(Brain::default().mind.borrow().mode(), MindMode::LocalFast);
}

#[test]
fn the_large_model_gets_what_needs_a_plan_and_has_the_same_hands() {
    let (mut brain, quick, duck, mut voice) = with_agent();
    let large = Script::default();
    brain.parked.chat = Some(Box::new(large.clone()));
    brain.choose_mind(MindMode::LocalFast, 1., None);
    brain.ask("Explore the room", false, None);
    assert_eq!((quick.told().len(), large.told().len()), (1, 0), "unless the operator chose it, the large one is not asked");
    brain.choose_mind(MindMode::LocalDeep26B, 1., None);
    brain.tick(&now(1., &duck), &mut voice);
    quick.told();
    quick.says([done(0)]);
    brain.tick(&now(1.1, &duck), &mut voice);
    brain.ask("How are you?", false, None);
    assert_eq!((quick.told().len(), large.told().len()), (1, 0));
    quick.says([done(0)]);
    brain.tick(&now(1.2, &duck), &mut voice);
    brain.ask("Explore the room and find my ball", false, None);
    let [Told::Ask(asked)] = &large.told()[..] else { panic!() };
    assert!(asked.contains("\"frontier_targets\":") && asked.contains("They: How are you?") && quick.told().is_empty(), "{asked}");
    // It moves the duck by the same calls.
    large.says([call("look_head", &[("head_yaw", "0.3")]), done(1)]);
    (0..60).for_each(|frame| brain.tick(&now(1.3 + f64::from(frame) / 60., &duck), &mut voice));
    assert!(brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::Head(_)) | UiCmd::Head(_)))));
    assert_eq!(large.told(), [Told::Answer(vec![false])]);
    // Where the operator lets no mind walk it about, this one does not either.
    brain.may_walk = false;
    large.says([call("explore_frontier", &[]), call("go_to_point", &[("x", "0.5"), ("y", "0")]), done(2)]);
    brain.tick(&now(2.4, &duck), &mut voice);
    assert_eq!((large.told(), brain.room.as_ref().unwrap().is_busy()), (vec![Told::Answer(vec![true, true])], false));
    let names = |plans| tools_for(plans).into_iter().map(|tool| tool.name).collect::<Vec<_>>();
    assert!(names(false).iter().all(|name| names(true).contains(name)) && room::FOR_PLANNERS.iter().all(|name| names(true).iter().any(|other| other == name) && !names(false).iter().any(|other| other == name)));
}

#[test]
fn a_plan_is_told_from_a_word() {
    for text in ["Explore the room", "Can you find my keys?", "Look closely at that", "Explain how does a volcano work", "Project a film about ants"] {
        assert!(needs_plan(text), "{text}");
    }
    for text in ["Hello!", "What do you see?", "Come here", "How are you?", "Turn off the lights"] {
        assert!(!needs_plan(text), "{text}");
    }
    assert_eq!(best_of(RATHER_LARGE, ["gemma-4-e4b-vision", "gemma-4-26b-a4b"]), Some("gemma-4-26b-a4b"));
    assert_eq!(best_of(RATHER_LARGE, ["gemma-4-e4b"]), Some("gemma-4-e4b"), "what is there is better than nothing");
}
