use super::motion::{Obs, MOST_TURN, REACH};
use super::presets::{NEW, PRESETS};
use super::script::{self, Progress, Term, Vm, MOST_PARAMS};
use super::trainer::{Rig, Trial, GATE, GATE_NEEDS};
use super::*;
use crate::test_alloc::measured;
use crate::types::OperatorStop;
use fab_microduck::policy_set::JointAxisMap;

fn compiled(text: &str) -> Arc<Program> {
    Arc::new(Program::compile(text).unwrap_or_else(|e| panic!("{e}\n{text}")))
}

fn preset(name: &str) -> Arc<Program> {
    compiled(PRESETS.iter().find(|(preset, _)| *preset == name).unwrap().1)
}

fn values(program: &Program) -> [f32; MOST_PARAMS] {
    let mut out = [0.; MOST_PARAMS];
    program.values_into(&program.defaults(), &mut out);
    out
}

const STANDS: Obs = Obs { tilt: 0., pitch: 0., roll: 0., yaw: 0., pitch_rate: 0., roll_rate: 0., height: 0., speed: 0., feet: [true; 2], fallen: false };

fn threads() -> Spawner {
    Arc::new(|name, run| std::thread::Builder::new().name(name.into()).spawn(run).map(drop).map_err(|e| e.to_string()))
}

#[test]
fn every_preset_compiles_and_its_bytes_hold_all_of_it() {
    for (name, text) in PRESETS.into_iter().chain([("new", NEW)]) {
        let program = compiled(text);
        let bytes = program.pack(&program.defaults());
        assert!(bytes.len() < 400, "{name}: {} bytes", bytes.len());
        let (ops, consts, numbers) = script::tests::unpack(&bytes).expect(name);
        assert_eq!((ops, &consts[..]), (program.ops.clone(), program.fixed()), "{name}");
        assert_eq!(numbers, values(&program)[..program.params.len()], "{name}");
    }
}

#[test]
fn a_mistake_is_told_with_its_line() {
    for (line, text) in [
        (1, "yield fly(1)"), (2, "yield balance(5, 1)\nyield balance(5)"), (2, "let a = 1\na = b\nyield balance(5, 1)"), (1, "param x = 9 [0..1]\nyield balance(x, 1)"),
        (3, "\nwhile 1 {\nyield balance(5, 1)"), (1, "break\nyield balance(5, 1)"), (1, "reward fame = 1\nyield balance(5, 1)"), (1, "let a = 1"), (1, "yield balance(5, duck.mood())"), (1, "$"), (1, ""),
    ] {
        let error = Program::compile(text).expect_err(text);
        assert_eq!(error.line, line, "{text}: {error}");
    }
}

#[test]
fn a_script_branches_and_counts_as_it_reads() {
    let program = compiled("param n = 3 [1..5]\nlet sum = 0\nfor i in 0..4 {\n  if i == 1 or i > 2 { sum = sum + i } else if not (i < 2) { sum = sum + 10 }\n}\nwhile true {\n  sum = sum - 1\n  if sum <= 12 { break }\n}\nyield balance(sum - 10, 1)\nyield head(0, 0, max(n, 2) / 10, 0, 1)");
    let (numbers, mut vm) = (values(&program), Vm::default());
    let mut lines = Vec::new();
    while vm.progress == Progress::Runs && lines.len() < 20 {
        vm.step(&program, &numbers, &STANDS);
        lines.push((vm.line, vm.used));
    }
    // 1 + 10 + 3 = 14, down to 12: two ticks, then the one that reads `n`.
    assert_eq!(lines, [(10, 0), (10, 0), (11, 1), (0, 0)]);
    assert_eq!(vm.progress, Progress::Done);
}

#[test]
fn a_script_that_never_yields_is_stopped_at_its_line() {
    let program = compiled("yield balance(1, 1)\nwhile true {}\nyield balance(1, 1)");
    let (numbers, mut vm) = (values(&program), Vm::default());
    for _ in 0..4 {
        let goals = vm.step(&program, &numbers, &STANDS);
        assert!(goals.joints.is_some(), "it goes on standing");
    }
    assert_eq!(vm.progress, Progress::Stuck(2));
}

#[test]
fn joints_keep_their_ranges_and_their_speed_whatever_is_asked() {
    let program = compiled("while true {\nyield pose(9, -9, 9, 9, -9, 1, 9)\nyield pose(-9, 9, -9, -9, 9, 1, 9)\nyield hop(99, 9, 9, 3)\nyield manual(-99, 2, 99, 99)\nyield one_foot(1, 9, 9, 3)\nyield spin(99, 9, 3)\nyield kick(-1, 99, 99, 3)\nyield crouch(9, 1, 99)\n}");
    let (numbers, mut vm) = (values(&program), Vm::default());
    let stands = JointAxisMap::real_hardware().standing_pose();
    let mut before = stands;
    for tick in 0..600 {
        let wild = (tick as f32 * 0.7).sin() * 3.;
        let obs = Obs { tilt: wild.abs(), pitch: wild, roll: -wild, pitch_rate: 40. * wild, roll_rate: -40. * wild, ..STANDS };
        let joints = vm.step(&program, &numbers, &obs).joints.expect("nobody fell");
        for i in 0..joints.len() {
            assert!((joints[i] - stands[i]).abs() <= REACH[i] + 1e-4, "joint {i} at {} in tick {tick}", joints[i]);
            assert!((joints[i] - before[i]).abs() <= MOST_TURN + 1e-4, "joint {i} jumped in tick {tick}");
        }
        before = joints;
    }
    assert!(vm.step(&program, &numbers, &Obs { fallen: true, ..STANDS }).joints.is_none(), "a duck that fell gets no torque");
    assert!(vm.step(&program, &numbers, &STANDS).joints.is_none() && vm.progress == Progress::Aborted, "and none after it");
    let mut stopped = Vm::default();
    stopped.step(&program, &numbers, &STANDS);
    stopped.stop();
    assert!(stopped.step(&program, &numbers, &STANDS).joints.is_none());
}

#[test]
fn a_control_step_and_a_whole_try_allocate_nothing() {
    let program = preset("360 Spin Hop");
    let (numbers, packed, mut vm) = (values(&program), program.defaults(), Vm::default());
    let (mut rig, trial) = (Rig::new(), Trial::nominal());
    rig.run(&program, &packed, &trial, None);
    assert_eq!(measured(|| (0..500).for_each(|_| _ = vm.step(&program, &numbers, &STANDS))), 0);
    assert_eq!(measured(|| _ = rig.run(&program, &packed, &trial, None)), 0);
}

#[test]
fn a_few_generations_make_a_better_hop_that_stands_the_same_with_any_threads() {
    let program = preset("Hop & Stick");
    let run = |helpers: usize| {
        let spawn = threads();
        let mut pool = Pool::new(helpers, &mut |name, run| spawn(name, run));
        let mut learner = Learner::new(program.clone(), &program.defaults(), SEED, false, &mut pool);
        for _ in 0..10 {
            learner.generation(&mut pool);
        }
        (learner.first, learner.score, learner.best.clone(), learner.outcome)
    };
    let (first, best, numbers, outcome) = run(3);
    assert!(best > first + 0.5, "{first} -> {best}");
    assert!(outcome.finished && !outcome.fell && outcome.terms[Term::Stability as usize] > 0.5, "{outcome:?}");
    assert_eq!((best, numbers), { let (_, best, numbers, _) = run(1); (best, numbers) });
}

#[test]
fn the_gate_lets_a_firm_behavior_through_and_no_topple() {
    let mut pool = Pool::new(0, &mut |_, _| Ok(()));
    let bow = preset("Victory Bow");
    let proof = Proof::of(&bow, &bow.defaults(), &mut pool);
    assert!(proof.is_ready() && proof.passed >= GATE_NEEDS && proof.passed <= GATE, "{}", proof.passed);
    assert!(proof.tape.len() > 50 && proof.tape.iter().any(|frame| frame.used != 0 && frame.line > 0));
    let topple = compiled("yield pose(-1, 0, -1, 0, 0, 40, 2)\nyield pose(-1, 0, -1, 0, 0, 40, 2)");
    let proof = Proof::of(&topple, &[], &mut pool);
    assert!(proof.outcome.fell && proof.passed == 0 && !proof.is_ready());
}

/// A robot that stands and may be moved.
fn elvis() -> DuckSnapshot {
    let mut duck = DuckSnapshot::new(DuckSource::LiveLink);
    (duck.connected, duck.session, duck.mode, duck.recovery) = (true, 3, DuckMode::Stand, FallRecoveryBadge::Armed);
    duck
}

#[test]
fn only_a_proven_pose_behavior_is_performed_and_a_stop_ends_it() {
    let mut pool = Pool::new(0, &mut |_, _| Ok(()));
    let bow = preset("Victory Bow");
    let proof = Arc::new(Proof::of(&bow, &bow.defaults(), &mut pool));
    let duck = elvis();
    let refused = |program: &Program, proof: Option<&Proof>, duck: &DuckSnapshot, stopped, docked| Performance::check(program, proof, duck, stopped, docked).is_err();
    assert!(!refused(&bow, Some(&proof), &duck, false, false));
    assert!(refused(&bow, None, &duck, false, false) && refused(&bow, Some(&proof), &duck, true, false) && refused(&bow, Some(&proof), &duck, false, true));
    assert!(refused(&bow, Some(&Proof { passed: GATE_NEEDS - 1, ..(*proof).clone() }), &duck, false, false));
    assert!(refused(&preset("Hop & Stick"), Some(&proof), &duck, false, false), "the link takes no joints");
    for change in [
        |duck: &mut DuckSnapshot| duck.connected = false, |duck: &mut DuckSnapshot| duck.fallen = true, |duck: &mut DuckSnapshot| duck.picked_up = true,
        |duck: &mut DuckSnapshot| duck.mode = DuckMode::Walk, |duck: &mut DuckSnapshot| duck.operator_stop = OperatorStop::Unconfirmed, |duck: &mut DuckSnapshot| duck.is_bridge = true,
    ] {
        let mut other = duck;
        change(&mut other);
        assert!(refused(&bow, Some(&proof), &other, false, false));
    }

    let mut performance = Performance::new(proof.clone(), &duck, 10.);
    let (mut now, mut poses) = (10., 0);
    let last = loop {
        match performance.step(now, &duck, false, false, false) {
            Step::Pose(UiCmd::Head(head), Some(UiCmd::BodyPose([height, roll, pitch]))) => {
                assert!(head.iter().all(|rad| rad.abs() < 0.9) && (-0.0301..=0.0081).contains(&height) && roll.abs() < 0.088 && pitch.abs() < 0.123);
                poses += 1;
            }
            Step::Wait => {}
            last => break last,
        }
        now += 0.008;
    };
    assert!(poses > 50 && poses <= proof.tape.len(), "{poses} poses");
    assert!(matches!(last, Step::Ends(_, Some(UiCmd::BodyPose(middle))) if middle == [0.; 3]));
    let begun = || Performance::new(proof.clone(), &duck, 10.);
    assert!(matches!(begun().step(10.1, &duck, true, false, false), Step::Breaks(_)));
    assert!(matches!(begun().step(10.1, &DuckSnapshot { session: 4, ..duck }, false, false, false), Step::Breaks(_)), "it is for one session alone");
    assert!(matches!(begun().step(10.1, &duck, false, false, true), Step::Ends(..)), "the operator takes over");
}

/// What a performance of it sends, to its end.
fn sent(proof: Arc<Proof>, duck: &DuckSnapshot) -> Vec<(UiCmd, Option<UiCmd>)> {
    let mut performance = Performance::new(proof, duck, 0.);
    let mut sent = Vec::new();
    for tick in 0.. {
        match performance.step((f64::from(tick) + 0.5) * f64::from(CONTROL_PERIOD), duck, false, false, false) {
            Step::Pose(head, body) => sent.push((head, body)),
            Step::Ends(head, body) => {
                sent.push((head, body));
                break;
            }
            other => panic!("{other:?} in tick {tick}"),
        }
    }
    sent
}

#[test]
fn numbers_beyond_all_measure_never_reach_a_joint_or_a_pose() {
    let mut pool = Pool::new(0, &mut |_, _| Ok(()));
    let is_sound = |(head, body): &(UiCmd, Option<UiCmd>)| match (head, body) {
        (UiCmd::Head(head), Some(UiCmd::BodyPose(body))) => head.iter().chain(body).all(|value| value.is_finite()),
        other => panic!("{other:?}"),
    };
    // The phase of the first two overflows; the others blend from one end of all numbers to the other.
    for text in ["yield dance(0.01, 1e38, 10)", "yield dance(0.01, 3e38, 200)", "yield lean(-3e38, -3e38, 5)\nyield lean(3e38, 3e38, 10)", "yield head(-3e38, 0, 0, -3e38, 5)\nyield head(3e38, 0, 0, 3e38, 10)"] {
        // A script has its numbers written out.
        let program = compiled(&text.replace("e38", &"0".repeat(38)));
        let (numbers, mut vm) = (values(&program), Vm::default());
        for tick in 0..220 {
            let goals = vm.step(&program, &numbers, &STANDS);
            assert!(goals.joints.unwrap().iter().chain(&goals.head).chain(&goals.body).all(|value| value.is_finite()), "{text} in tick {tick}: {goals:?}");
        }
        let proof = Proof::of(&program, &[], &mut pool);
        assert!(!proof.tape.is_empty() && proof.tape.iter().all(|frame| frame.head.iter().chain(&frame.body).all(|value| value.is_finite())), "{text}");
        assert!(sent(Arc::new(proof), &elvis()).iter().all(is_sound), "{text}");
    }
    // Nor do they where a tape has them all the same.
    let bow = preset("Victory Bow");
    let mut proof = Proof::of(&bow, &bow.defaults(), &mut pool);
    for (frame, wild) in proof.tape.iter_mut().zip([f32::NAN, f32::INFINITY, f32::NEG_INFINITY].into_iter().cycle()) {
        (frame.head, frame.body) = ([wild; 4], [wild; 3]);
    }
    assert!(sent(Arc::new(proof), &elvis()).iter().all(|poses| is_sound(poses) && poses.1 == Some(UiCmd::BodyPose([0.; 3]))));
}

#[test]
fn elvis_on_his_stock_system_gets_poses_of_his_head_alone_and_no_roll() {
    let mut pool = Pool::new(0, &mut |_, _| Ok(()));
    let nod = compiled("yield head(0.1, 0.2, 0.3, 0.2, 10)\nyield balance(10, 1)");
    let proof = Arc::new(Proof::of(&nod, &[], &mut pool));
    let duck = DuckSnapshot { is_bridge: true, ..elvis() };
    assert_eq!(Performance::check(&nod, Some(&proof), &duck, false, false), Ok(()));
    let heads = |duck: &DuckSnapshot| sent(proof.clone(), duck).into_iter().map(|(head, body)| match head {
        UiCmd::Head(head) => (head, body.is_some()),
        other => panic!("{other:?}"),
    }).collect::<Vec<_>>();
    let stock = heads(&duck);
    assert!(stock.iter().all(|(head, has_body)| head[3] == 0. && !has_body) && stock.iter().any(|(head, _)| head[2] > 0.2));
    assert!(heads(&elvis()).iter().any(|(head, has_body)| head[3].abs() > 0.1 && *has_body), "MakepadOS takes all of it");
}

/// Waits for the trainer, but not for ever.
fn until(training: &mut Training, what: &str, is: impl Fn(&Training) -> bool) {
    let began = Instant::now();
    while !is(training) {
        assert!(began.elapsed().as_secs() < 20, "{what}: {:?}", training.said);
        std::thread::sleep(std::time::Duration::from_millis(2));
        training.poll();
    }
}

#[test]
fn what_was_learned_is_kept_and_comes_back_as_it_was() {
    let dir = std::env::temp_dir().join(format!("duck-behaviors-{}", std::process::id()));
    let tried = |training: &Training| training.current().is_some_and(|report| report.proof.is_some());
    let mut training = Training::start_with(&dir, 2, threads()).unwrap();
    assert!(training.open("Happy Bounce"));
    until(&mut training, "a try", tried);
    training.set_varies(false);
    training.toggle_training();
    until(&mut training, "three generations", |training| training.report.generation >= 3 && training.report.best > training.report.first);
    training.toggle_training();
    until(&mut training, "a pause", |training| !training.is_training());
    training.name = "Élan / ../bounce".into();
    training.save();
    until(&mut training, "the library", |training| training.report.library.len() == 1);
    let (text, packed, best) = (training.text.clone(), training.packed.clone(), training.report.best);
    drop(training);

    let mut again = Training::start_with(&dir, 0, threads()).unwrap();
    until(&mut again, "the library", |training| training.report.library.len() == 1);
    assert_eq!(again.named_in("Hey Elvis, do the élan bounce!").as_deref(), Some("Élan / ../bounce"));
    assert_eq!((again.named_in("do you like it?"), again.named_in("Show me the Victory Bow").as_deref()), (None, Some("Victory Bow")));
    assert!(again.open("Élan / ../bounce"));
    assert_eq!((&again.text, &again.packed), (&text, &packed));
    until(&mut again, "a new try", tried);
    assert_eq!(again.report.best, best, "the same numbers do the same");

    // An edit is another behavior: what was proven counts no more, and what was learned stays.
    again.edit(text.replace("for i in 0..3", "for i in 0..2"));
    assert!(again.current().is_none() && again.packed == packed && again.is_changed);
    again.edit("yield".into());
    assert!(again.program.is_err() && again.running().is_none() && again.frame().is_some());
    again.edit(text);
    assert_eq!(again.packed, packed, "a half typed line costs nothing");
    until(&mut again, "the try of the edit", tried);
    let shown = again.replay(0., &DuckSnapshot::new(DuckSource::Sim)).unwrap();
    again.scrub(1.);
    let end = again.replay(0.1, &shown).unwrap();
    assert!(end.step > shown.step && !again.plays() && again.progress() == 1.);
    again.forget();
    until(&mut again, "the library", |training| training.report.library.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
