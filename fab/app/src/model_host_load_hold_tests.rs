    use super::load_hold::LoadHold;
    use super::*;
    use fab_model::eval::{BuildGate, Evaluator};
    use std::time::{Duration, Instant};

    /// The hold on loads is each load's own: its build stops at the hold past its first step,
    /// its bar at the next step's start and staying there, while a build for another job runs
    /// through, whether it was handed no gate or the held load's. Let go, the held build goes on
    /// to its end; cancelled (its cancel hook wakes it), it ends there, in the step it held at. The
    /// hold keeps each load it held, with that step.
    #[test]
    fn a_held_load_stops_its_own_build_and_no_other() {
        let source = format!("{}object(m.box({{size: [1mm 1mm 1mm]}}))\n", fab_model::program::EMPTY);
        let hold = Arc::new(LoadHold::new());
        let gate = |job: &JobHandle| {
            let (hold, job) = (hold.clone(), job.reporter());
            BuildGate { job: job.id(), at_second_step: Box::new(move || hold.wait(&job)) }
        };
        // `job`'s build of the box with `gate` on its evaluator, on a thread of its own: whether it built
        let build = |job: &JobHandle, gate: Option<BuildGate>| {
            let (source, job) = (source.clone(), job.reporter());
            std::thread::spawn(move || {
                let mut eval = Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
                eval.gate = gate;
                let _current = jobs::enter(Some(job));
                fab_model::FabModel::with_script("held", "block.cad.splash", &source).evaluate(&mut eval, None).is_ok()
            })
        };
        for cancel in [false, true] {
            hold.set(true);
            let woken = hold.clone();
            let held = JobSpec::new("held").on_cancel(move || woken.wake()).start();
            let other = JobSpec::new("other").start();
            let loading = build(&held, Some(gate(&held)));
            let asked = Instant::now();
            while hold.waiting().1 != [held.id()] {
                assert!(!loading.is_finished(), "the held load's build ended before the hold");
                assert!(asked.elapsed() < Duration::from_secs(120), "the held load's build never reached the hold");
                std::thread::sleep(Duration::from_millis(1));
            }
            let bar = || jobs::board().get(held.id()).map(|j| (j.fraction, j.stage_words())).expect("the held job");
            let at = bar();
            assert!(at.0.is_some_and(|f| f > 0.0 && f < 1.0), "the held bar is not past 0: {at:?}");
            assert!(["building", "measuring the parts", "laying out the plate"].iter().any(|w| at.1.starts_with(w)), "the held bar names no build step: {at:?}");
            assert!(build(&other, None).join().unwrap(), "another job's build did not run while a load was held");
            assert!(build(&other, Some(gate(&held))).join().unwrap(), "another job's build handed the held load's gate did not run");
            assert_eq!(hold.waiting().1, vec![held.id()], "another job's build stopped at the hold");
            assert!(!loading.is_finished(), "the held load's build went on while held");
            assert_eq!(bar(), at, "the held load's bar moved");
            if cancel {
                assert!(jobs::board().cancel(held.id()), "the held load could not be cancelled");
            } else {
                hold.set(false);
            }
            let built = loading.join().unwrap();
            assert_eq!(built, !cancel, "let go, the held build did not build; cancelled, it built on");
            let (_, waiting, held_loads) = hold.waiting();
            assert!(waiting.is_empty(), "a load still waits at the hold");
            assert_eq!(held_loads, vec![(held.id(), at.1.clone())], "the hold does not keep the load it held, at its step");
            if cancel {
                assert_eq!(bar().1, at.1, "the cancelled load began a step past the hold");
            }
        }
    }
