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
    let args: Args = of.iter().chain(&[("agent", "test")]).map(|(key, value)| (key.to_string(), value.to_string())).collect();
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

/// Whether the duck was told to walk. It leans and looks about by itself all the time.
fn drives(brain: &Brain) -> bool {
    brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Drive(stick)) if stick.speeds != [0.; 3]))
}

/// Whether the room walks the duck.
fn walks(brain: &Brain) -> bool {
    brain.room.as_ref().unwrap().is_busy()
}

#[test]
fn no_mind_walks_on_when_click_to_go_is_switched_off() {
    let walk: &[(&str, &str)] = &[("op", "go_to"), ("x", "0.5"), ("y", "0")];
    let (mut brain, _, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, walk, 1.1)));
    brain.tick(&now(1.1, &duck), &mut voice);
    assert!(walks(&brain) && !brain.let_walk(true) && walks(&brain));
    assert!(brain.let_walk(false) && !walks(&brain), "the app then tells it to stand");
    assert!(!is_accepted(act(&brain, walk, 1.1)), "before any frame");
    brain.acts.clear();
    brain.tick(&now(1.2, &duck), &mut voice);
    assert!(!drives(&brain) && event(&brain, 0).is_some_and(|(kind, what)| kind == "skill_blocked" && what.contains("Click to Go")), "{:?}", event(&brain, 0));
    // Accepted, and switched off before the next frame.
    brain.let_walk(true);
    assert!(is_accepted(act(&brain, &[("op", "follow"), ("target", "person")], 1.3)));
    brain.may_walk = false;
    brain.tick(&now(1.3, &duck), &mut voice);
    assert!(brain.companion.engine.playing().is_none() && !drives(&brain) && !brain.mind.borrow().is_acting());

    // The large model's walks end as well, also where the quick one was chosen meanwhile.
    let (mut brain, _, duck, mut voice) = with_agent();
    let large = Script::default();
    brain.parked.chat = Some(Box::new(large.clone()));
    brain.choose_mind(MindMode::LocalDeep26B, 1., None);
    brain.ask("Explore the room", false, None);
    large.says([call("scan_surroundings", &[]), done(1)]);
    brain.tick(&now(1.1, &duck), &mut voice);
    assert!(walks(&brain));
    brain.choose_mind(MindMode::LocalFast, 1.1, None);
    assert!(brain.let_walk(false) && !walks(&brain));
    brain.tick(&now(1.2, &duck), &mut voice);
    assert!(matches!(&large.told()[..], [Told::Ask(_), Told::Answer(refused)] if *refused == [true]));
    // Nothing else of its walks begins.
    let args = |name: &str| match name {
        "walk" => vec![("vx", "0.1"), ("duration_s", "1")],
        "go_to_place" => vec![("name", "desk")],
        "go_to_point" => vec![("x", "0.5"), ("y", "0")],
        "walk_to_object" => vec![("object", "chair")],
        "find_object" => vec![("query", "ball")],
        _ => vec![],
    };
    brain.acts.clear();
    large.says(tools::WALKS.iter().map(|name| call(name, &args(name))).chain([done(tools::WALKS.len())]));
    brain.tick(&now(1.3, &duck), &mut voice);
    assert_eq!(large.told(), [Told::Answer(vec![true; tools::WALKS.len()])]);
    assert!(!walks(&brain) && !drives(&brain) && brain.companion.engine.playing().is_none());
    assert!(tools::WALKS.iter().all(|name| all_tools().iter().any(|tool| tool.name == *name)));
}

#[test]
fn with_the_quick_model_a_person_sends_it_about_and_the_switch_still_ends_that() {
    let (mut brain, quick, duck, mut voice) = with_agent();
    brain.choose_mind(MindMode::LocalFast, 1., None);
    brain.acts.clear();
    assert!(!brain.let_walk(false), "nothing walks");
    brain.ask("Look what is here", false, None);
    quick.says([call("scan_surroundings", &[]), done(1)]);
    brain.tick(&now(1.1, &duck), &mut voice);
    assert!(walks(&brain));
    assert!(brain.let_walk(false) && !walks(&brain));
}

#[test]
fn a_stop_with_more_behind_it_halts_what_an_agent_does() {
    for over_speech in [false, true] {
        let (mut brain, _, duck, mut voice) = with_agent();
        assert!(is_accepted(act(&brain, &[("op", "follow"), ("target", "person")], 1.1)));
        (0..30).for_each(|frame| brain.tick(&now(1.1 + f64::from(frame) / 60., &duck), &mut voice));
        assert_eq!(brain.companion.engine.playing(), Some(Play::FollowMe));
        let clip = Clip { source: Source::Room, over_speech, ..Clip::default() };
        assert!(brain.hear("Elvis, stop and look at me", clip, &mut voice), "it is told to stand");
        assert!(brain.companion.engine.playing().is_none() && !brain.mind.borrow().is_acting());
        let heard = (0..3).filter_map(|after| event(&brain, after)).any(|(kind, what)| kind == "speech_heard" && what == "Elvis, stop and look at me");
        assert!(heard, "the rest is the agent's");
        brain.tick(&now(1.7, &duck), &mut voice);
        assert!(!is_accepted(act(&brain, &[("op", "scan_room")], 1.8)) && is_accepted(act(&brain, &[("op", "look_at"), ("yaw_rad", "0.1")], 1.8)));
    }
}

#[test]
fn a_stop_ends_a_nod_in_the_middle() {
    let (mut brain, _, duck, mut voice) = with_agent();
    let turns = |brain: &Brain| brain.acts.iter().filter(|act| matches!(act, Act::Send(UiCmd::Scoped(_, Motion::Head([_, pitch, ..]))) if (pitch - 0.3).abs() < 1e-6 || (pitch + 0.1).abs() < 1e-6)).count();
    assert!(is_accepted(act(&brain, &[("op", "emote"), ("kind", "nod")], 1.1)));
    brain.tick(&now(1.1, &duck), &mut voice);
    assert_eq!(turns(&brain), 1);
    assert!(is_accepted(act(&brain, &[("op", "stop")], 1.2)));
    brain.acts.clear();
    (0..120).for_each(|frame| brain.tick(&now(1.2 + f64::from(frame) / 60., &duck), &mut voice));
    assert!(turns(&brain) == 0 && !brain.mind.borrow().is_acting(), "{:?}", brain.acts);
    let ends: Vec<_> = (0..2).filter_map(|after| event(&brain, after)).collect();
    assert!(ends.iter().any(|(kind, what)| *kind == "skill_blocked" && what.starts_with("emote")), "{ends:?}");
}

#[test]
fn a_dance_leaves_the_lamp_to_the_agent_that_it_tells_of() {
    let lights = |brain: &Brain| brain.acts.iter().any(|act| matches!(act, Act::Send(UiCmd::Flashlight(_))));
    let (mut brain, _, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, &[("op", "emote"), ("kind", "dance")], 1.1)));
    (0..120).for_each(|frame| brain.tick(&now(1.1 + f64::from(frame) / 60., &duck), &mut voice));
    assert!(brain.companion.engine.playing() == Some(Play::Dance) && !lights(&brain));
    // Without an agent it dances by its light, and what that was before is known to whoever takes the lamp.
    brain.choose_mind(MindMode::LocalFast, 3.2, None);
    brain.begin_dance();
    (0..120).for_each(|frame| brain.tick(&now(3.2 + f64::from(frame) / 60., &duck), &mut voice));
    assert!(lights(&brain) && brain.companion.give_lamp() == Some(duck.flashlight_rgb));
}

#[test]
fn the_duck_that_an_agent_walks_is_told_to_stand_and_not_the_next_one() {
    let (mut brain, _, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, &[("op", "go_to"), ("x", "0.5"), ("y", "0")], 1.1)));
    brain.tick(&now(1.1, &duck), &mut voice);
    assert!(walks(&brain));
    assert!(brain.change_duck(Some(&mut voice)), "the app sends it before it turns to the next one");
    assert!(!walks(&brain) && !brain.mind.borrow().is_agent() && !brain.acts.iter().any(tools::stands_still), "{:?}", brain.acts);
    assert!(!brain.change_duck(Some(&mut voice)), "once");
}

#[test]
fn an_agent_that_calls_its_last_request_off_leaves_a_duck_that_stands() {
    let (mut brain, _, duck, mut voice) = with_agent();
    assert!(is_accepted(act(&brain, &[("op", "go_to"), ("x", "0.5"), ("y", "0")], 1.1)));
    brain.tick(&now(1.1, &duck), &mut voice);
    brain.mind.borrow_mut().ask("1", "wait_event", vec![("agent".into(), "test".into())], 1.1);
    brain.mind.borrow_mut().forget_call("1");
    brain.acts.clear();
    brain.tick(&now(1.2, &duck), &mut voice);
    assert!(!walks(&brain) && brain.acts.iter().any(tools::stands_still) && brain.mind.borrow().is_agent());
}
