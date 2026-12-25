
    use super::*;
    use crate::blend::blend_setback::fill_hole_counted;
    use crate::math::Vec3;

    fn corner(radii: [f64; 3], frame: usize, concave: bool) -> (Vec<Face>, Vec<Edge>) {
        let unit = |i: usize| {
            let mut xyz = [0.0; 3];
            xyz[(i + frame) % 3] = 1.0;
            Vec3::new(xyz[0], xyz[1], xyz[2])
        };
        let faces = (0..3)
            .map(|i| Face {
                point: Point3::default(),
                normal: unit(i) * if concave { 1.0 } else { -1.0 },
                ..Face::default()
            })
            .collect();
        let edges = (0..3)
            .map(|i| Edge {
                away: unit(i),
                radius: radii[i],
                faces: [(i + 1) % 3, (i + 2) % 3],
            })
            .collect();
        (faces, edges)
    }

    /// The search's rounds looking ahead on threads give what one step at a time gives:
    /// every field, the work counts too (solidcore#3574), on corners that certify at once,
    /// bisect, and certify nowhere.
    #[test]
    fn a_search_on_threads_is_the_search_on_one() {
        let kernel = Kernel::default();
        for (radii, setbacks, most) in [
            ([2.0, 3.0, 4.0], [4.5, 4.75, 6.0], None),
            ([2.0, 3.0, 4.0], [4.5, 4.75, 4.5], Some([20.0, 20.0, 4.5])),
            ([2.0, 3.0, 4.0], [4.25; 3], None),
            ([5.0; 3], [8.0; 3], None),
            ([2.0, 3.0, 4.0], [4.5, 4.75, 6.0], Some([4.5, 4.75, 6.0])),
        ] {
            let (faces, edges) = corner(radii, 0, false);
            let most = most.as_ref().map(<[_; 3]>::as_slice);
            let one = certified_scale_on(&kernel, &faces, &edges, &setbacks, most, 1).unwrap();
            for depth in 2..=MOST_ROUND_DEPTH {
                let ahead =
                    certified_scale_on(&kernel, &faces, &edges, &setbacks, most, depth).unwrap();
                assert_eq!(one, ahead, "{radii:?} {setbacks:?} depth {depth}");
                assert_eq!(one.scale.to_bits(), ahead.scale.to_bits());
            }
        }
    }

    /// An attempt told to stop (`with_attempt_stop`, as the look-ahead tells a node its
    /// ancestors' verdicts turned the path away from) gives up with `Cancelled`, at a scale
    /// that certifies and at one that fails; with its flag clear it is the attempt made
    /// without one: the same verdict and the same work.
    #[test]
    fn an_attempt_told_to_stop_gives_up_and_one_left_alone_is_unchanged() {
        let kernel = Kernel::default();
        let (faces, edges) = corner([2.0, 3.0, 4.0], 0, false);
        let setbacks = [4.5, 4.75, 6.0];
        let model = Model {
            kernel: &kernel,
            faces: &faces,
            edges: &edges,
            setbacks: &setbacks,
            most: None,
            size: 6.0,
        };
        for i in [1000, 1056] {
            let plain = model.attempt(i).unwrap();
            let left =
                with_attempt_stop(Arc::new(AtomicBool::new(false)), || model.attempt(i)).unwrap();
            assert_eq!(plain.certified, left.certified, "{i}");
            assert_eq!(plain.work, left.work, "{i}");
            let stopped = with_attempt_stop(Arc::new(AtomicBool::new(true)), || model.attempt(i));
            assert!(
                matches!(&stopped, Err(r) if matches!(r.error, crate::error::SolidError::Cancelled { .. })),
                "{i}: {:?}",
                stopped.map(|a| a.certified)
            );
            // the flag is this thread's only while the attempt runs
            assert_eq!(model.attempt(i).unwrap().certified, plain.certified);
        }
    }

    /// A stopped attempt that panics leaves no flag behind: the thread's next fill runs whole.
    #[test]
    fn a_panic_out_of_a_stopped_attempt_leaves_no_flag() {
        let stopped = std::panic::catch_unwind(|| {
            with_attempt_stop(Arc::new(AtomicBool::new(true)), || {
                assert!(super::super::attempt_stopped());
                panic!("an attempt that panics");
            });
        });
        assert!(stopped.is_err());
        assert!(!super::super::attempt_stopped());
        // nested: the outer flag is back after the inner one panics
        with_attempt_stop(Arc::new(AtomicBool::new(true)), || {
            let inner = std::panic::catch_unwind(|| {
                with_attempt_stop(Arc::new(AtomicBool::new(false)), || panic!("inner"));
            });
            assert!(inner.is_err());
            assert!(super::super::attempt_stopped());
        });
        assert!(!super::super::attempt_stopped());
    }

    /// A fill whose degrees below 9 run beside 9 (`Probe::lower_beside`) is the fill with its
    /// degrees one at a time: the same fill or refusal, built or certify only, on corners
    /// whose fills certify at 9, below 9 only, or nowhere. One at a time, the cheap degrees go
    /// first (`CHEAP_DEGREE`): where one of them certifies, 9 is not solved, so a built fill
    /// is the same with no more programmes solved.
    #[test]
    fn lower_degrees_beside_nine_are_the_degrees_one_at_a_time() {
        let kernel = Kernel::default();
        // fills a cheap degree certified, 9 not solved
        let mut cheaper = 0;
        for (radii, setbacks) in [
            ([2.0, 3.0, 4.0], [4.5, 4.75, 6.0]),
            ([2.0, 3.0, 4.0], [4.25; 3]),
            ([5.0; 3], [8.0; 3]),
            ([5.0; 3], [5.5; 3]),
        ] {
            let (faces, edges) = corner(radii, 0, false);
            for k in [1.0, 1.03, 1.06, 1.11, 1.3, 2.0] {
                let ks: Vec<f64> = setbacks.iter().map(|s| s * k).collect();
                let surfaces = model_rounds(&faces, &edges, &ks).unwrap();
                let rounds: Vec<_> = surfaces.iter().map(ModelRound::round).collect();
                for certify_only in [false, true] {
                    let run = |lower_beside| {
                        let mut probe = Probe {
                            fill: true,
                            certify_only,
                            lower_beside,
                            ..Probe::default()
                        };
                        let mut stats = FillStats::default();
                        let made =
                            fill_hole_probe(&kernel, &faces, &rounds, 1e-9, &mut probe, &mut stats);
                        (format!("{made:?}"), stats)
                    };
                    let ((one, one_work), (beside, beside_work)) = (run(false), run(true));
                    let at = format!("{radii:?} {setbacks:?} at {k}, certify only {certify_only}");
                    assert_eq!(one, beside, "{at}");
                    assert_eq!(one_work.uncertified, beside_work.uncertified, "{at}");
                    // certify only, one at a time stops at the first cheap degree that certifies
                    // or goes on to 9 after the cheap ones: its work is not the 9-first order's
                    // either way, only its verdict is
                    if !certify_only {
                        assert!(one_work.solves <= beside_work.solves, "{at}");
                        if one_work.solves < beside_work.solves {
                            cheaper += 1;
                        }
                    }
                }
            }
        }
        assert!(
            cheaper > 0 || solidcore_par::threads() < 3,
            "no fill took a cheap degree"
        );
    }

    #[test]
    fn thousandth_scales_and_attempt_budget() {
        let kernel = Kernel::default();
        // The last column: the QPs the search solved with each attempt's degrees least first,
        // the order before degree 9 first (the same counts on Linux and Windows x86-64). The
        // search must now solve fewer.
        for (radii, setbacks, most, want, least_first) in [
            ([2.0, 3.0, 4.0], [4.5, 4.75, 6.0], None, 1.056, Some(35)),
            ([1.0, 1.5, 2.0], [2.25, 2.375, 3.0], None, 1.056, Some(35)),
            (
                [2.0, 3.0, 4.0],
                [4.5, 4.75, 4.5],
                Some([20.0, 20.0, 4.5]),
                1.046,
                Some(39),
            ),
            // Eight of its twelve attempts certify below degree 9, each solving degree 9 first,
            // one QP more: it solves fewer than least first's 34 only where degree 9 decides
            // at least three of its four failing attempts, so no bound.
            ([2.0, 3.0, 4.0], [4.25; 3], None, 1.110, None),
            // One certifying attempt, one QP more than least first's 2 (its budget further on).
            ([5.0; 3], [8.0; 3], None, 1.0, None),
            // Every edge held at its original setback: no scale can certify.
            (
                [2.0, 3.0, 4.0],
                [4.5, 4.75, 6.0],
                Some([4.5, 4.75, 6.0]),
                0.0,
                Some(10),
            ),
        ] {
            let (faces, edges) = corner(radii, 0, false);
            let result = certified_scale(
                &kernel,
                &faces,
                &edges,
                &setbacks,
                most.as_ref().map(<[_; 3]>::as_slice),
            )
            .unwrap();
            println!(
                "scale {} attempts {} solves {} rows {} held {} steps {}",
                result.scale,
                result.attempts,
                result.solves,
                result.qp_rows_built,
                result.qp_peak_rows_held,
                result.qp_steps
            );
            assert_eq!(result.scale, want);
            assert!(result.attempts <= 12);
            // Degree 9 first, as the corner's own fill: a failing attempt that degree 9 proves
            // unmet solves that one programme, where least first solved five. Which failing
            // attempts' degree 9 is not proven infeasible, and so still solve five, differs
            // between targets and machines, so the count is held below least first's, not
            // pinned. Every attempt solves degree 9 at least.
            if let Some(least_first) = least_first {
                assert!(result.solves < least_first, "QP count {}", result.solves);
            }
            assert!(result.solves >= result.attempts);
            assert!(result.qp_rows_built > 0);
            assert!(result.qp_peak_rows_held <= result.qp_rows_built);
            assert!(result.qp_steps >= result.solves);
            // Work budgets leave room for floating-point branch differences while
            // rejecting the former full matrices (up to 693,051 retained rows) and, on
            // aarch64, the degrees below 9 a failing attempt tried (the fork's 20b1c01 took
            // 120,513 steps in one degree-7 programme of the first corner). The QP bounds
            // above reject that order; a long programme below 9 in an attempt whose degree 9
            // is not proven infeasible is caught by the step budget only.
            assert!(result.qp_rows_built <= 12_000_000);
            assert!(result.qp_peak_rows_held <= 16_000);
            assert!(result.qp_steps <= 25_000);
            if want == 1.0 {
                // The r=5, setback=8 corner needs no scale search. Its dense
                // programme built 430,962 rows and retained 254,037 at peak. Its one
                // attempt solves degree 9 before the least degree that certifies: three
                // programmes, 22 steps on x86-64.
                assert!(result.solves <= 3);
                assert!(result.qp_rows_built <= 10_000);
                assert!(result.qp_peak_rows_held <= 2_000);
                assert!(result.qp_steps <= 32);
            }
            assert_eq!(
                result.attempts,
                if want == 1.0 {
                    1
                } else if want == 0.0 {
                    2
                } else {
                    12
                }
            );
            assert_eq!(result.reason.is_some(), want == 0.0);
        }
    }

    /// A search attempt fills its model as the corner's own fill does (`fill_hole_counted`,
    /// which tries its cheap degrees before 9): degree 9 first, then up from the least
    /// degree, and gives the same verdict; one that
    /// certifies stops at its first certified degree. An attempt whose degree 9 proves the
    /// sector conditions unmet stops there with that one programme, its verdict that of every
    /// degree by degree raising (from the least degree up, each failing attempt of the first
    /// corner solved five, and on aarch64 one of degree 7 took 120,513 steps).
    #[test]
    fn search_attempts_fill_as_the_corner_does() {
        let kernel = Kernel::default();
        let (faces, edges) = corner([2.0, 3.0, 4.0], 0, false);
        let setbacks = [4.5, 4.75, 6.0];
        let model = Model {
            kernel: &kernel,
            faces: &faces,
            edges: &edges,
            setbacks: &setbacks,
            most: None,
            size: setbacks.iter().copied().fold(0.0, f64::max),
        };
        // 1 fails (the search's first attempt), 1.056 is the least scale that certifies
        for (k, certifies) in [(1.0, false), (1.056, true)] {
            let mut search = FillStats::default();
            assert_eq!(model.run(k, None, &mut search).unwrap(), certifies);
            let ks = model.at(k).unwrap();
            let surfaces = model_rounds(&faces, &edges, &ks).unwrap();
            let rounds: Vec<_> = surfaces.iter().map(ModelRound::round).collect();
            let tol = 1.0e-9 * (1.0 + k * model.size);
            let mut own = FillStats::default();
            let fill = fill_hole_counted(&kernel, &faces, &rounds, 1, tol, true, &mut own);
            println!(
                "scale {k} search solves {} steps {} own solves {} steps {}",
                search.solves, search.qp_steps, own.solves, own.qp_steps
            );
            assert_eq!(fill.is_ok(), certifies, "scale {k}");
            if certifies {
                // the attempt asks only whether a degree certifies (`Probe::certify_only`):
                // it stops at the first that does, degree 9 where it is, and the corner's
                // own fill goes on to its least certified degree, so the attempt does the
                // same programmes up to there and none after
                assert!(search.solves <= own.solves, "scale {k}");
                assert!(search.qp_steps <= own.qp_steps, "scale {k}");
            } else {
                // the corner's own fill tries its cheap degrees (up to CHEAP_DEGREE) before
                // 9, whose proof then ends it as it ends the attempt: the attempt's
                // programme, and at most one more per cheap degree
                let cheap = super::super::graph::CHEAP_DEGREE - 2;
                assert!(own.solves >= search.solves, "scale {k}");
                assert!(own.solves <= search.solves + cheap, "scale {k}");
                assert!(own.qp_steps >= search.qp_steps, "scale {k}");
            }
            if !certifies {
                assert_eq!(search.solves, 1, "degree 9's proof ends the attempt");
            }
        }
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
