
    use super::*;

    #[test]
    fn all_turns_every_flag_on_and_default_none() {
        assert!(UpstreamFixes::all().flags().all(|(_, on)| on));
        assert!(UpstreamFixes::default().flags().all(|(_, on)| !on));
        assert_eq!(
            UpstreamFixes::all().flags().count(),
            UpstreamFixes::NAMES.len()
        );
    }

    #[test]
    fn kernel_is_send() {
        fn assert_send<T: Send + core::fmt::Debug>() {}
        fn assert_send_sync<T: Send + Sync + Clone + core::fmt::Debug + Default>() {}
        assert_send::<Kernel>();
        assert_send_sync::<CancelToken>();
    }

    #[test]
    fn either_token_fires_with_each_and_cancels_only_its_own() {
        let (a, b, c) = (CancelToken::new(), CancelToken::new(), CancelToken::new());
        let ab = a.either(&b);
        let abc = ab.either(&c);
        assert!(!ab.is_cancelled() && !abc.is_cancelled());
        c.cancel();
        assert!(abc.is_cancelled() && !ab.is_cancelled());
        c.reset();
        b.cancel();
        assert!(ab.is_cancelled() && abc.is_cancelled() && !a.is_cancelled());
        b.reset();
        ab.cancel();
        assert!(a.is_cancelled() && !b.is_cancelled() && abc.is_cancelled());
    }

    #[test]
    fn fuel_runs_out_after_its_limit_as_out_of_fuel_and_cancel_stays_cancel() {
        let t = CancelToken::with_fuel(2);
        assert_eq!(t.out_of_fuel(), None);
        assert_eq!(t.check("kernel::a"), Ok(()));
        assert_eq!(t.check("kernel::b"), Ok(()));
        assert_eq!(
            t.check("kernel::c"),
            Err(SolidError::OutOfFuel {
                operation: "kernel::c",
                spent: 3,
                limit: 2,
            })
        );
        assert!(t.is_cancelled() && t.check("kernel::d").is_err_and(|e| e.is_out_of_fuel()));
        assert_eq!(t.out_of_fuel(), Some((5, 2)), "reading spends nothing");
        // sub-kernels share the tank through clones and joined tokens
        t.reset();
        let app = CancelToken::new();
        let joined = t.either(&app);
        let mut k = Kernel::default();
        k.set_cancel_token(joined.clone());
        assert_eq!(k.check_cancelled("kernel::e"), Ok(()));
        assert!(!k.is_cancelled());
        assert!(k
            .check_cancelled("kernel::f")
            .is_err_and(|e| e.is_out_of_fuel() && e.is_cancelled()));
        assert_eq!(joined.out_of_fuel(), Some((3, 2)));
        // the application's cancel is a cancel, even with the tank empty
        app.cancel();
        assert_eq!(
            k.check_cancelled("kernel::g"),
            Err(SolidError::cancelled("kernel::g"))
        );
        // an after_polls token is no fuel: its stop stays a cancel
        let p = CancelToken::after_polls(1);
        assert_eq!(p.out_of_fuel(), None);
        assert_eq!(
            p.check("kernel::h"),
            Err(SolidError::cancelled("kernel::h"))
        );
        assert_eq!(
            CancelToken::with_fuel(0)
                .check("kernel::i")
                .map_err(|e| e.kind()),
            Err(crate::error::ErrorKind::OutOfFuel)
        );
    }

    #[test]
    fn after_polls_cancels_from_its_nth_poll_and_counts_every_poll() {
        assert_eq!(CancelToken::new().polls(), None);
        let t = CancelToken::after_polls(3);
        assert_eq!(t.polls(), Some(0));
        assert!(!t.is_cancelled());
        assert_eq!(t.check("kernel::test"), Ok(()));
        assert_eq!(
            t.check("kernel::test"),
            Err(SolidError::cancelled("kernel::test"))
        );
        // cancelled from the third poll on, and every poll counted
        assert!(t.is_cancelled());
        assert_eq!(t.polls(), Some(4));
        // a clone shares the count; a kernel's polls are the token's
        let mut k = Kernel::default();
        k.set_cancel_token(t.clone());
        t.reset();
        assert_eq!(t.polls(), Some(0));
        assert!(!k.is_cancelled());
        assert_eq!(k.check_cancelled("kernel::test"), Ok(()));
        assert!(k.is_cancelled());
        assert_eq!(t.polls(), Some(3));
        // from the first poll for 0 and 1; cancel() at once
        assert!(CancelToken::after_polls(0).is_cancelled());
        assert!(CancelToken::after_polls(1).is_cancelled());
        let c = CancelToken::after_polls(u64::MAX);
        assert!(!c.is_cancelled());
        c.cancel();
        assert!(c.is_cancelled());
        assert_eq!(c.polls(), Some(2));
    }

    #[test]
    fn either_counts_a_poll_on_each_counting_token_of_its_chain() {
        let (a, b) = (
            CancelToken::after_polls(u64::MAX),
            CancelToken::after_polls(2),
        );
        let ab = a.either(&b);
        assert!(!ab.is_cancelled());
        // the joined token counts as a, and its poll is one of a and one of b
        assert_eq!(
            (ab.polls(), a.polls(), b.polls()),
            (Some(1), Some(1), Some(1))
        );
        // b's second poll cancels b and the joined token, not a
        assert!(ab.is_cancelled());
        assert!(b.is_cancelled() && !a.is_cancelled());
        assert_eq!((a.polls(), b.polls()), (Some(3), Some(3)));
        // a token that counts nothing, joined with b: b counts the poll, the joined token none
        let plain = CancelToken::new().either(&b);
        assert!(plain.is_cancelled());
        assert_eq!((plain.polls(), b.polls()), (None, Some(4)));
        // a's countdown is the joined token's too, and an earlier cancel skips no count
        let (c, d) = (
            CancelToken::after_polls(1),
            CancelToken::after_polls(u64::MAX),
        );
        let cd = c.either(&d);
        assert!(cd.is_cancelled() && cd.is_cancelled());
        assert_eq!((c.polls(), d.polls()), (Some(2), Some(2)));
    }

    /// Work beside the caller answers through `join`, counts its polls on the caller's token,
    /// and, dropped unjoined, stops at its next poll without the caller's token firing.
    #[test]
    fn work_beside_answers_counts_its_polls_and_stops_when_dropped() {
        let mut k = Kernel::default();
        assert_eq!(k.spawn_beside(|_| 7).join(), Some(7));

        let counted = CancelToken::after_polls(u64::MAX);
        k.set_cancel_token(counted.clone());
        let polled = k.spawn_beside(|view| view.check_cancelled("kernel::test"));
        assert_eq!(polled.join(), Some(Ok(())));
        assert_eq!(counted.polls(), Some(1));

        let (started, ready) = std::sync::mpsc::channel();
        let (stopped, done) = std::sync::mpsc::channel();
        let beside = k.spawn_beside(move |view| {
            let _ = started.send(());
            while view.check_cancelled("kernel::test").is_ok() {
                std::thread::yield_now();
            }
            let _ = stopped.send(());
        });
        ready.recv().unwrap();
        drop(beside);
        done.recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        assert!(!k.is_cancelled());
    }

    #[test]
    fn cancel_token_round_trip() {
        let mut k = Kernel::default();
        assert!(k.cancel.is_none());
        assert!(k.cancel_token().is_none());
        assert!(!k.is_cancelled());
        assert_eq!(k.check_cancelled("kernel::test"), Ok(()));

        let token = CancelToken::new();
        k.set_cancel_token(token.clone());
        assert!(k.cancel_token().is_some());
        assert!(!k.is_cancelled());
        assert!(format!("{token:?}").contains("false"));
        assert_eq!(k.check_cancelled("kernel::test"), Ok(()));

        token.cancel();
        assert!(k.is_cancelled());
        assert!(format!("{token:?}").contains("true"));
        assert_eq!(
            k.check_cancelled("kernel::test"),
            Err(SolidError::cancelled("kernel::test"))
        );

        token.reset();
        assert!(!k.is_cancelled());
        assert_eq!(k.check_cancelled("kernel::test"), Ok(()));

        k.clear_cancel_token();
        assert!(k.cancel.is_none());
        assert_eq!(k.check_cancelled("kernel::test"), Ok(()));
    }

    #[test]
    fn work_counters_count_until_reset() {
        let k = Kernel::default();
        let w = &k.work_counters;
        let counts = |w: &WorkCounters| {
            (
                w.face_pairs(),
                w.loops_classified(),
                w.wall_body_copies(),
                w.proto_edge_intersections(),
                w.loop_walks(),
                w.ball_certified_roots(),
                w.shell_traversal_faces(),
                w.proto_vertex_point_solves(),
                w.merge_record_visits(),
                w.infinite_region_searches(),
                w.curved_edge_runs(),
                w.read_only_face_point_classes(),
            )
        };
        assert_eq!(counts(w), (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0));
        w.add_face_pair();
        w.add_face_pair();
        w.add_loop_classified();
        w.add_wall_body_copy();
        w.add_proto_edge_intersection();
        w.add_loop_walk();
        w.add_loop_walk();
        w.add_loop_walk();
        w.add_ball_certified_root();
        w.add_shell_traversal_face();
        w.add_proto_vertex_point_solve();
        w.add_merge_record_visits(3);
        w.add_infinite_region_search();
        w.add_infinite_region_search();
        w.add_curved_edge_run();
        w.add_read_only_face_point_class();
        w.add_read_only_face_point_class();
        assert_eq!(counts(w), (2, 1, 1, 1, 3, 1, 1, 1, 3, 2, 1, 2));
        // each kernel counts its own work
        assert_eq!(Kernel::default().work_counters.face_pairs(), 0);
        w.reset();
        assert_eq!(counts(w), (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0));
    }

    #[test]
    fn default_tolerances_match_smmath() {
        let t = Tolerances::default();
        assert_eq!(t.zone_tol_3d, 1.0e-5);
        assert_eq!(t.xsect_tol_3d, 2.0e-5);
        assert_eq!(t.approx_tol_3d, 5.0e-6);
        assert_eq!(t.ang_tol_rad(), 0.5 * crate::math::PI / 180.0);
    }

    #[test]
    fn splitmix64_reference_sequence() {
        // Reference values of SplitMix64 seeded with 0 (Vigna's splitmix64.c).
        let mut r = Rng::new(0);
        assert_eq!(r.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(r.next_u64(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(r.next_u64(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn rng_is_deterministic_and_in_range() {
        let mut k1 = Kernel::default();
        let k2 = Kernel::new(&KernelOptions::default());
        let (mut r1, mut r2) = (k1.seeded_rng(), k2.seeded_rng());
        for _ in 0..1000 {
            let a = r1.next_f64();
            assert_eq!(a, r2.next_f64());
            assert!((0.0..1.0).contains(&a));
            let s = r1.next_signed_unit();
            assert_eq!(s, r2.next_signed_unit());
            assert!((-1.0..1.0).contains(&s));
        }
        k1.caches.clear();
    }

    /// Every generator a kernel hands out starts at its seed, however many were handed out
    /// and drawn from before; another seed gives another sequence.
    #[test]
    fn every_seeded_rng_starts_at_the_kernels_seed() {
        let k = Kernel::new(&KernelOptions {
            seed: 12_345,
            ..KernelOptions::default()
        });
        assert_eq!(k.seed, 12_345);
        let mut first = k.seeded_rng();
        let drawn: Vec<u64> = (0..5).map(|_| first.next_u64()).collect();
        let mut second = k.seeded_rng();
        assert_eq!(second, Rng::new(12_345));
        assert_eq!((0..5).map(|_| second.next_u64()).collect::<Vec<_>>(), drawn);
        assert_eq!(Kernel::default().seed, Rng::DEFAULT_SEED);
        assert_ne!(Kernel::default().seeded_rng().next_u64(), drawn[0]);
    }
    #[test]
    fn optional_query_observes_cancellation_without_spending_geometry_fuel() {
        let original = CancelToken::with_fuel(3);
        let work = crate::geom::context::ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = original.observation_only(&work).unwrap();
        for _ in 0..100 {
            assert!(query.check("query").is_ok());
        }
        assert_eq!(original.polls(), Some(0));
        assert_eq!(original.out_of_fuel(), None);
        assert!(original.check("geometry").is_ok());
        assert_eq!(original.polls(), Some(1));
        assert!(query.check("query").is_ok());
        assert_eq!(original.polls(), Some(1));
        original.cancel();
        assert!(query
            .check("query")
            .is_err_and(|e| matches!(e, SolidError::Cancelled { .. })));
        assert_eq!(original.polls(), Some(1));
    }

    #[test]
    fn optional_query_preserves_joined_real_stop_reasons_without_counting() {
        let fuel = CancelToken::with_fuel(1);
        let other = CancelToken::after_polls(2);
        let original = fuel.either(&other);
        let work = crate::geom::context::ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = original.observation_only(&work).unwrap();
        assert!(query.check("query").is_ok());
        assert_eq!(fuel.polls(), Some(0));
        assert_eq!(other.polls(), Some(0));
        assert!(fuel.check("geometry").is_ok());
        assert!(fuel.check("geometry").is_err_and(|e| e.is_out_of_fuel()));
        assert!(matches!(
            query.check("query"),
            Err(SolidError::OutOfFuel {
                spent: 2,
                limit: 1,
                ..
            })
        ));
        other.cancel();
        assert!(query
            .check("query")
            .is_err_and(|e| matches!(e, SolidError::Cancelled { .. })));
        assert_eq!(fuel.polls(), Some(2));
        assert_eq!(other.polls(), Some(0));
    }

    #[test]
    fn optional_query_work_stop_does_not_cancel_or_spend_original_token() {
        let original = CancelToken::with_fuel(3);
        let work = crate::geom::context::ProofWork::new(crate::prism::sheet::READ_WORK);
        let query = original.observation_only(&work).unwrap();
        assert!(!work.charge(None));
        assert!(query
            .check("optional proof")
            .is_err_and(|e| e.is_out_of_fuel()));
        assert_eq!(original.polls(), Some(0));
        assert_eq!(original.out_of_fuel(), None);
        assert!(original.check("geometry").is_ok());
        assert!(original.observation_only(&work).is_none());
    }
    #[test]
    fn proof_kernel_view_observes_without_spending_original_fuel() {
        let token = CancelToken::with_fuel(3);
        let mut original = Kernel::default();
        original.set_cancel_token(token.clone());
        let work = crate::geom::context::ProofWork::new(crate::prism::sheet::READ_WORK);
        let view = original.optional_proof_view(&work).unwrap();
        assert_eq!(view.seed, original.seed);
        assert_eq!(view.memoize_curve_caches, original.memoize_curve_caches);
        for _ in 0..100 {
            assert!(view.check_cancelled("query").is_ok());
        }
        assert_eq!(token.polls(), Some(0));
        token.cancel();
        assert!(view
            .check_cancelled("query")
            .is_err_and(|e| matches!(e, SolidError::Cancelled { .. })));
        assert_eq!(token.polls(), Some(0));
    }

    #[test]
    fn diagnostic_query_observes_external_cancel_without_spending_fuel() {
        let fuel = CancelToken::with_fuel(1);
        let stop = CancelToken::new();
        let mut kernel = Kernel::default();
        kernel.set_cancel_token(fuel.either(&stop));
        kernel.with_diagnostic_query(|query| {
            for _ in 0..3 {
                assert!(query.check_cancelled("diagnostic").is_ok());
            }
            assert!(kernel.check_cancelled("geometry").is_ok());
            assert!(kernel
                .check_cancelled("geometry")
                .is_err_and(|e| e.is_out_of_fuel()));
            assert!(query
                .check_cancelled("diagnostic")
                .is_err_and(|e| e.is_out_of_fuel()));
            stop.cancel();
            assert!(matches!(
                query.check_cancelled("diagnostic"),
                Err(SolidError::Cancelled { .. })
            ));
        });
        assert_eq!(fuel.polls(), Some(2));
    }

    #[test]
    fn extracted_ordinary_metadata_view_keeps_its_existing_polling_behavior() {
        let token = CancelToken::with_fuel(3);
        let mut original = Kernel::default();
        original.set_cancel_token(token.clone());
        let view = original.metadata_view(&original.context);
        assert!(view.check_cancelled("ordinary cache").is_ok());
        assert_eq!(token.polls(), Some(1));
    }

    #[test]
    fn a_later_real_flag_dominates_a_spent_optional_poll_allowance() {
        // Owner64 + observation token64 leave exactly0 or1 optional poll unit.
        for allowance in [128, 129] {
            let fuel = CancelToken::with_fuel(0);
            assert!(fuel.check("geometry").unwrap_err().is_out_of_fuel());
            let flag = CancelToken::new();
            let joined = fuel.either(&flag);
            let work = crate::geom::context::ProofWork::new(allowance);
            let observed = joined.observation_only(&work).unwrap();
            flag.cancel();
            let error = observed.check("optional pair").unwrap_err();
            assert!(matches!(error, SolidError::Cancelled { .. }));
            assert_eq!(fuel.polls(), Some(1));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
