
    use super::*;
    use crate::geom::tol::USE_DEFAULT;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::{create_box, create_cylinder};
    use crate::surface::plane::Plane;
    use crate::topology::brep::p2::ArenaNotifyState;
    use crate::topology::brep::p3::new_brep;
    use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
    use crate::topology::brep_cache::{arena_identity, CacheObject};
    use crate::topology::topology_traverser::Marks;

    #[test]
    fn focused_broad_phase_stays_within_its_sweep_budget() {
        let bbox = Extent3d::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0));
        let entries: Vec<_> = (0..2048)
            .map(|face| FaceEntry {
                face: FaceId::from_index(face),
                bbox,
                edges: Vec::new(),
            })
            .collect();
        let options = SelfIntersectionProbeOptions::default()
            .with_focus_boxes(vec![bbox])
            .with_max_pair_tests(1);
        // Every pair is focused. An unbounded scan would keep going because the other bucket is empty.
        let polls = u64::try_from((MAX_SWEEP_VISITS + entries.len()) / 256 + 2).unwrap();
        let mut kernel = Kernel::default();
        kernel.set_cancel_token(crate::kernel::CancelToken::after_polls(polls));
        assert_eq!(
            collect_candidate_pairs(&kernel, &entries, &options)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn clean_block_and_cylinder_have_no_self_intersection() {
        let mut k = Kernel::default();
        let mut block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 8.0, 6.0).unwrap();
        assert_eq!(
            find_non_adjacent_crossing(&k, &mut block, &SelfIntersectionProbeOptions::default())
                .unwrap(),
            None
        );

        let mut cyl = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 5.0, 12.0).unwrap();
        assert_eq!(
            find_non_adjacent_crossing(&k, &mut cyl, &SelfIntersectionProbeOptions::default())
                .unwrap(),
            None
        );
    }

    #[test]
    fn crossing_non_adjacent_planar_faces_are_reported_and_respect_budget_and_slot_cap() {
        let mut k = Kernel::default();
        let mut brep = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let p1 = Plane::from_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let p2 = Plane::from_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let domain = Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0);
        let (f1, f2) = {
            let mut state = ArenaNotifyState::new(&brep);
            let mut env = state.env(None);
            let mut marks = Marks::default();
            let keys = |f| arena_identity(CacheObject::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &keys,
            };
            let f1 = create_face_from_surface(
                &mut k,
                &mut brep,
                Some(Surface::from(p1)),
                &domain,
                &mut fenv,
            )
            .unwrap();
            let f2 = create_face_from_surface(
                &mut k,
                &mut brep,
                Some(Surface::from(p2)),
                &domain,
                &mut fenv,
            )
            .unwrap();
            (f1, f2)
        };
        brep.refresh_cached_topology();

        let hit =
            find_non_adjacent_crossing(&k, &mut brep, &SelfIntersectionProbeOptions::default())
                .unwrap()
                .expect("crossing faces must be detected");
        assert_eq!((hit.face_a, hit.face_b), (f1.min(f2), f1.max(f2)));
        assert!(
            hit.at.y.abs() <= 1e-5 && hit.at.z.abs() <= 1e-5,
            "{:?}",
            hit.at
        );
        assert!(hit.at.x.abs() < 5.0, "{:?}", hit.at);

        // Zero budget skips all pair tests.
        let zero = SelfIntersectionProbeOptions::default().with_max_pair_tests(0);
        assert_eq!(
            find_non_adjacent_crossing(&k, &mut brep, &zero).unwrap(),
            None
        );

        // Slot cap excluding f2 skips the pair.
        let capped =
            SelfIntersectionProbeOptions::default().with_max_face_slot(Some(f1.max(f2).index()));
        assert_eq!(
            find_non_adjacent_crossing(&k, &mut brep, &capped).unwrap(),
            None
        );

        // Cancellation propagates immediately as Cancelled rather than Ok(None).
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let err =
            find_non_adjacent_crossing(&k, &mut brep, &SelfIntersectionProbeOptions::default())
                .unwrap_err();
        assert!(err.is_cancelled(), "expected Cancelled, got {err:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
