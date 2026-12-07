
    use super::borrowed_tests::{register, Identities};
    use super::*;
    use crate::blend::hcr::HcrOptions;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent3d::Extent3d;
    use crate::sweep::topology_sweep::engine::SweepTargets;
    use crate::sweep::topology_sweep::geometry::SweepGeometry;
    use crate::sweep::topology_sweep::{SweepGeometryCreation, TopologySweep};
    #[test]
    fn public_sweep_early_failure_restores_shared_and_distinct_flags() {
        for shared in [false, true] {
            let mut k1 = Kernel::default();
            let mut k2 = Kernel::default();
            k2.context.set_doing_boolean(true);
            let mut original = Brep::new_with_infinite_region().unwrap();
            let mut destination = Brep::new_with_infinite_region().unwrap();
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attrs = AttributeStore::new();
            let mut next_handle = 0;
            let mut store =
                SweepStore::new(&Identities, &mut records, &mut attrs, &mut next_handle);
            let c1 = store.register_kernel(&mut k1).unwrap();
            let c2 = if shared {
                c1
            } else {
                store.register_kernel(&mut k2).unwrap()
            };
            let source = register(&mut store, c1, &mut original).unwrap();
            let dest = register(&mut store, c2, &mut destination).unwrap();
            let region = store.infinite_region(dest).unwrap();
            let before_source = store.kernel(source).unwrap().context.doing_boolean();
            let before_dest = store.kernel(dest).unwrap().context.doing_boolean();
            let mut targets = SweepTargets {
                faces_higher: Some(vec![Some((source, FaceId::from_index(123)))]),
                ..SweepTargets::default()
            };
            let error = TopologySweep::default()
                .do_sweep(
                    &mut store,
                    &SweepGeometry::Base(SweepGeometryCreation::default()),
                    Some(source),
                    Some((dest, region)),
                    &mut targets,
                )
                .unwrap_err();
            assert!(matches!(error, SolidError::NotFound { .. }));
            assert_eq!(
                store.kernel(source).unwrap().context.doing_boolean(),
                before_source
            );
            assert_eq!(
                store.kernel(dest).unwrap().context.doing_boolean(),
                before_dest
            );
            assert_eq!(
                store
                    .bodies
                    .slots
                    .iter()
                    .filter(|e| e
                        .as_ref()
                        .is_some_and(|e| !matches!(e.body, Body::Borrowed(_))))
                    .count(),
                0
            );
        }
    }
    #[test]
    fn hcr_scene_access_and_idempotent_release() {
        let mut k = Kernel::default();
        let mut original = Brep::new_with_infinite_region().unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::new();
        let mut next_handle = 0;
        let mut store = SweepStore::new(&Identities, &mut records, &mut attrs, &mut next_handle);
        let c = store.register_kernel(&mut k).unwrap();
        let original = register(&mut store, c, &mut original).unwrap();
        let hcr = Hcr::from_scene(
            store.kernel(original).unwrap(),
            Brep::new_with_infinite_region().unwrap(),
            &Axis2Placement::default(),
            Extent3d::new(),
            HcrOptions {
                approx_tol_3d: 0.01,
                ang_tol_rad: 0.02,
                display_seams: true,
                display_smooth_edges: true,
            },
        );
        let scene = store.retain_hcr(original, hcr).unwrap();
        assert!(std::ptr::eq(
            store.brep(scene).unwrap(),
            store.hcr_session(scene).unwrap().scene_brep()
        ));
        store.brep_mut(scene).unwrap().set_editing_enabled(true);
        assert!(store
            .hcr_session(scene)
            .unwrap()
            .scene_brep()
            .editing_enabled());
        store
            .with_breps_mut(scene, original, |_, s, d, _, _, _, _| {
                assert!(s.editing_enabled());
                assert!(!d.editing_enabled());
                Ok(())
            })
            .unwrap();
        store.delete_brep(scene);
        store.delete_brep(scene);
        assert!(store.hcr_session(scene).is_err());
        assert!(store.brep(scene).is_err());
        assert!(store.brep(original).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
