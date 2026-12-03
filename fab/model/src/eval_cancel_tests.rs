    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;

    /// The step a job is in: its stage's head (what runs in a step follows it after a " · ").
    fn step_of(job: makepad_jobs::JobId) -> String {
        let stage = makepad_jobs::board().get(job).map(|s| s.stage).unwrap_or_default();
        stage.split(" · ").next().unwrap_or_default().to_string()
    }

    /// What the next build is told apart from: the built instances' graphs, by identity, and the
    /// parts' frames and keys.
    fn record(e: &Evaluator) -> (Option<Vec<*const Graph>>, String) {
        (e.last.as_ref().map(|l| l.iter().map(|l| Arc::as_ptr(&l.graph)).collect()), format!("{:?}", e.last_parts))
    }

    /// A cancel raised at any check a build makes ends the build cancelled where it was: no step
    /// begins past it (the job's step is still the one it was in), and the evaluator keeps the
    /// record of the build before it, what the next build is told apart from. A held load's cancel,
    /// raised at its gate, stops the step in flight there. The build that sees no cancel completes.
    /// (A proof a cancel cuts short is never kept: [`super::extent_tests`].)
    #[test]
    fn a_cancel_begins_no_step_and_keeps_no_record() {
        // two hinged parts, one filled: every kind of step (joints sized, parts built and
        // measured, joints fitted, the plate laid out, painted and checked)
        let source = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\n\nlet a = m.box({size: [20mm, 6mm, 20mm] at: [0, 3mm, 0]})\nlet b = m.box({size: [20mm, 6mm, 20mm] at: [22mm, 3mm, 0]})\nlet pa = m.union(a, m.cylinder({radius: 4mm height: 6mm at: [11mm, 3mm, 0]}))\nlet pb = m.union(b, m.cylinder({radius: 4mm height: 6mm at: [11mm, 3mm, 0]}))\nlet h = m.hinge(pa, pb, {at: [11mm, 0, 0]})\nobject(pa, name: \"Probe\")\nm.fill(pb, Material{albedo: [0.9 0.7 0.1] name: \"Gold\"})\n";
        let c = crate::FabModel::with_script("test", "t.cad.splash", source).compile().unwrap_or_else(|f| panic!("{f}"));
        let mut e = Evaluator::new(fab_plate::machine::Machine::dual_nozzle_350(), crate::Modelling::Exact);
        e.evaluate(&c, None).unwrap_or_else(|f| panic!("{f}"));
        let mut before = record(&e);
        assert!(before.0.is_some(), "a build keeps its record");
        // the cancel raised at the 1st check, then the 2nd, ... until a build makes fewer checks
        let mut cancelled_in: BTreeSet<String> = BTreeSet::new();
        let mut cancels = 0;
        for at in 1.. {
            let job = makepad_jobs::JobSpec::new("a build").start();
            let id = job.reporter().id();
            let (checks, raised_in) = (Cell::new(0), RefCell::new(None));
            let stop = || {
                checks.set(checks.get() + 1);
                if checks.get() == at {
                    *raised_in.borrow_mut() = Some(step_of(id));
                    makepad_jobs::board().cancel(id);
                }
                checks.get() >= at
            };
            let built = makepad_jobs::with_current(Some(job.reporter()), || e.evaluate(&c, Some(&stop)).map(|_| ()));
            let Some(was) = raised_in.take() else {
                // past its last check: no cancel, a whole build, its record the next one's
                built.unwrap_or_else(|f| panic!("{f}"));
                before = record(&e);
                job.done();
                break;
            };
            assert_eq!(step_of(id), was, "a step began after a cancel at check {at}");
            match built {
                Err(f) => {
                    assert_eq!(f.message, "cancelled", "a cancel at check {at}: {f}");
                    assert!(record(&e) == before, "a build cancelled at check {at} wrote its record");
                    cancelled_in.insert(was);
                    cancels += 1;
                    job.cancelled();
                }
                // past its last stop: it completes, its record the next one's
                Ok(()) => {
                    before = record(&e);
                    job.done();
                }
            }
        }
        // from before the first step to the last, in each step that checks in its course (one
        // that does not, its meshes built before, is checked at its start, in the step before)
        let steps: Vec<&str> = cancelled_in.iter().map(String::as_str).collect();
        println!("cancel sweep: {cancels} builds cancelled, in {steps:?}");
        for step in ["", "sizing the joints", "building", "measuring the parts", "laying out the plate"] {
            assert!(steps.iter().any(|s| s.starts_with(step) && (step.is_empty() == s.is_empty())), "no cancel in {step:?}: {steps:?}");
        }

        // a held load's cancel: at its gate, as its second step begins
        let job = makepad_jobs::JobSpec::new("a held build").start();
        let id = job.reporter().id();
        let held_in = Arc::new(std::sync::Mutex::new(String::new()));
        let held = held_in.clone();
        e.gate = Some(BuildGate {
            job: id,
            at_second_step: Box::new(move || {
                *held.lock().unwrap() = step_of(id);
                makepad_jobs::board().cancel(id);
            }),
        });
        let built = makepad_jobs::with_current(Some(job.reporter()), || e.evaluate(&c, None).map(|_| ()));
        assert!(matches!(&built, Err(f) if f.message == "cancelled"), "a build cancelled at its gate: {built:?}");
        let held_in = held_in.lock().unwrap().clone();
        assert!(!held_in.is_empty(), "the gate never ran");
        assert_eq!(step_of(id), held_in, "a step began after the gate's cancel");
        assert!(record(&e) == before, "a build cancelled at its gate wrote its record");
        job.cancelled();
    }
