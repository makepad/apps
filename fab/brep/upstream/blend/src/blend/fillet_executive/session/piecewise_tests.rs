
    use super::*;
    use crate::math::Point3;

    #[test]
    fn piecewise_merge_fillets_one_box_edge() {
        let mut k = Kernel::default();
        let mut target = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let edges = p1::edges(&target, None).unwrap();
        {
            let mut session = FilletSession::new(&mut k, &mut target).unwrap();
            session
                .prepare_constant_radius_edges(&mut k, &edges[..1], 0.5, 1, 1, 1.0)
                .unwrap();
            session.set_do_piecewise_merge(true);
            session.do_fillet(&mut k).unwrap();
        }
        // the six box faces and the fillet face
        assert_eq!(p1::faces(&target, None).unwrap().len(), 7);
    }

    /// The void-flag pass holds a real `SmNewMarkAndLock` (2809-2856): one unlocked
    /// mark is advanced and stays locked through manifold construction, topology
    /// removal and the intermediate body's deletion, then is released.
    #[test]
    fn piecewise_void_flags_claim_and_release_a_real_mark() {
        let mut k = Kernel::default();
        let mut target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let edges = p1::edges(&target, None).unwrap();
        let before = k.context.current_mark(MarkType::Mark);
        {
            let mut session = FilletSession::new(&mut k, &mut target).unwrap();
            session
                .prepare_constant_radius_edges(&mut k, &edges[..1], 0.5, 1, 1, 1.0)
                .unwrap();
            session.set_do_piecewise_merge(true);
            session.do_fillet(&mut k).unwrap();
            assert!(session.objects.intermediate.is_none());
        }
        assert!(k.context.current_mark(MarkType::Mark) > before);
        for mark in [MarkType::Mark, MarkType::Mark2, MarkType::Mark3] {
            assert!(!k.context.is_mark_locked(mark));
        }
    }

    /// Private regression for the adapter's registration step, before its Boolean.
    /// Native `DoPiecewiseMerge` never changes an existing geometry's owner merely
    /// to name it for the merge (SmFilletExecutive.cpp2676-2800).
    #[test]
    fn piecewise_registration_preserves_original_issued_curve_owner() {
        let mut k = Kernel::default();
        let mut target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let session = FilletSession::new(&mut k, &mut target).unwrap();
        let serial = session.objects.target_serial;
        let edge = p1::edges(session.objects.target, None)
            .unwrap()
            .into_iter()
            .find(|&edge| {
                let owner = session
                    .objects
                    .target
                    .edge(edge)
                    .unwrap()
                    .curve
                    .as_ref()
                    .unwrap()
                    .owner();
                owner.is_some() && owner != Some(topology_ref(serial, EntityRef::Edge(edge)))
            })
            .expect("the real primitive retains its producer owner before merge registration");
        let original_identity = crate::topology::brep::p3::edge_curve_identity(
            &mut k.context,
            session.objects.target,
            edge,
        )
        .unwrap()
        .unwrap();
        let original_curve = session
            .objects
            .target
            .edge(edge)
            .unwrap()
            .curve
            .as_ref()
            .unwrap();
        let original_owner = original_curve.owner();
        let parameter = original_curve.natural_interval().evaluate(0.5);
        let original_point = original_curve.evaluate_point(&k, parameter).unwrap();
        let original_body_key = session.objects.target.key();
        let original_naming = session.objects.target.naming();

        // Exact production call at piecewise_merge's pre-adoption boundary.
        issue_actual_curve_identities(&mut k.context, session.objects.target).unwrap();

        let current_curve = session
            .objects
            .target
            .edge(edge)
            .unwrap()
            .curve
            .as_ref()
            .unwrap();
        assert_eq!(current_curve.notify_key(), Some(original_identity.key));
        assert_eq!(
            current_curve.evaluate_point(&k, parameter).unwrap(),
            original_point
        );
        assert_eq!(session.objects.target.key(), original_body_key);
        assert_eq!(session.objects.target.naming(), original_naming);
        eprintln!("actual_curve={original_identity:?} original_owner={original_owner:?} registration_owner={:?}", current_curve.owner());
        assert_eq!(current_curve.owner(), original_owner,
            "registering the existing target must not rewrite the same actual curve's producer owner");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
