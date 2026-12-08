    use super::*;

    #[test]
    fn a_colour_switch_keeps_the_current_slice() {
        for mode in [fab_plate::ColourMode::Model, fab_plate::ColourMode::Material] {
            assert!(!shapes_model(&Job::ColourMode(mode, true)), "the worker would invalidate the live slice");
        }
    }

    #[test]
    fn a_queued_job_says_what_it_waits_for() {
        let (a, b) = (JobSpec::new("first").start(), JobSpec::new("second").start());
        let words_of = |h: &JobHandle| jobs::board().get(h.id()).unwrap().stage_words();
        let mut words = WorkerWords { doing: Some("the print setup".to_string()), queued: vec![a.reporter(), b.reporter()] };
        words.set(Some("the print setup".to_string()), None);
        assert_eq!(words_of(&b), "waiting for the print setup");
        // The first takes its turn: the second names it, and the first's words stay its own.
        a.stage("cutting", None, None);
        words.set(Some("rebuilding the plate".to_string()), Some(a.id()));
        assert_eq!(words_of(&a), "cutting");
        assert_eq!(words_of(&b), "waiting for rebuilding the plate");
        words.set(None, None);
        assert_eq!(words_of(&b), "waiting for a free worker thread");
        a.done();
        b.done();
    }
