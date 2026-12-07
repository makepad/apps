
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::math::Point2;
    use crate::surface::plane::Plane;
    use crate::surface::surface::Surface;

    fn plane_face(model: &mut PrimitiveModel<'_>, brep: BrepId) -> FaceId {
        let plane = Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap();
        let mut face = None;
        model
            .surface_face(
                brep,
                Surface::from(plane),
                Extent2d::from_points(Point2::ZERO, Point2::new(1.0, 1.0)),
                &mut face,
            )
            .unwrap();
        face.unwrap()
    }

    /// A primitive that adds its faces one at a time carries one notification record map
    /// across its edits, so the work of readying the records does not grow with the faces
    /// already in the B-rep. Seeding a map from scratch visits every object of the B-rep;
    /// doing that once per added face is quadratic in the faces, which is what made a
    /// revolve of a many-segment profile slow (solidcraft#15786).
    #[test]
    fn adding_many_faces_readies_the_records_without_reseeding_the_whole_brep() {
        use crate::topology::brep::p2::seeded;
        let faces_of = |n: usize| -> (u64, u64, usize) {
            let mut kernel = Kernel::default();
            let brep = crate::topology::brep::p3::new_brep(
                &mut kernel,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            let mut model = PrimitiveModel::new(&mut kernel, brep);
            let _ = seeded::take();
            for _ in 0..n {
                plane_face(&mut model, PrimitiveModel::MAIN);
            }
            let (calls, entities) = seeded::take();
            let made = SweepAccess::faces(&mut model, PrimitiveModel::MAIN)
                .unwrap()
                .len();
            (calls, entities, made)
        };
        // the faces are really made, so the counts below are not of an empty run
        let (small_calls, small_entities, small_faces) = faces_of(8);
        let (big_calls, big_entities, big_faces) = faces_of(32);
        assert_eq!((small_faces, big_faces), (8, 32));
        // Four times the faces must not cost about sixteen times the readying. A map seeded
        // per face visits every object of the B-rep each time: here that is hundreds of
        // visits for 8 faces and thousands for 32. Reusing the map seeds none.
        assert!(
            big_entities <= 4 * small_entities + 8 * big_faces as u64,
            "readying grew faster than the faces: {small_entities} entities in {small_calls} seedings for {small_faces} faces, {big_entities} in {big_calls} for {big_faces}"
        );
        // and the work per face does not grow with the faces already there
        assert!(
            big_entities <= 8 * big_faces as u64,
            "{big_faces} faces cost {big_entities} entity visits in {big_calls} seedings"
        );
    }

    #[test]
    fn hcr_scene_is_a_model_brep_until_deleted() {
        let mut kernel = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut kernel,
            Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let mut model = PrimitiveModel::new(&mut kernel, brep);
        let scene = SweepAccess::hcr(
            &mut model,
            PrimitiveModel::MAIN,
            Axis2Placement::IDENTITY,
            0.001,
            5.0 * crate::math::PI / 180.0,
            false,
            false,
            true,
        )
        .unwrap()
        .brep;
        assert_ne!(scene, PrimitiveModel::MAIN);
        assert!(!SweepAccess::faces(&mut model, scene).unwrap().is_empty());
        assert!(model.hcr_session(scene).is_ok());
        assert!(model.hcr_session(PrimitiveModel::MAIN).is_err());
        SweepAccess::delete_brep(&mut model, scene);
        assert!(model.hcr_session(scene).is_err());
        assert!(SweepAccess::brep(&model, scene).is_err());
        assert!(model.into_brep().is_ok());
    }

    #[test]
    fn delete_brep_refuses_the_main_brep() {
        let mut kernel = Kernel::default();
        let brep = crate::topology::brep::p3::new_brep(
            &mut kernel,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let mut model = PrimitiveModel::new(&mut kernel, brep);
        let other = SweepAccess::new_brep(&mut model, PrimitiveModel::MAIN).unwrap();
        SweepAccess::delete_brep(&mut model, PrimitiveModel::MAIN);
        SweepAccess::delete_brep(&mut model, other);
        // a deleted B-rep's id is a defect keeping upstream's `NER` status
        let e = model.take_brep(other).unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert!(e.is_defect(), "{e}");
        assert_eq!(
            e.primitive_failure(),
            Some(&PrimitiveFailure::Defect { why: NO_BREP })
        );
        assert!(model.into_brep().is_ok());
    }

    #[test]
    fn rotational_face_deletion_edits_only_the_selected_model_brep() {
        let mut kernel = Kernel::default();
        let brep = crate::topology::brep::p3::new_brep(
            &mut kernel,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let mut model = PrimitiveModel::new(&mut kernel, brep);
        let main_face = plane_face(&mut model, PrimitiveModel::MAIN);
        let second = model.new_brep(PrimitiveModel::MAIN).unwrap();
        let second_face = plane_face(&mut model, second);
        // Stable arena indices overlap across these two distinct B-reps.
        assert_eq!(main_face, second_face);
        model.set_editing(second, true).unwrap();
        model
            .delete_primitive_faces(second, &[second_face])
            .unwrap();
        let selected = model.brep(second).unwrap();
        assert!(selected.face_list().is_empty());
        assert!(selected.edge_list().is_empty());
        assert!(selected.vertex_list().is_empty());
        let main = model.brep(PrimitiveModel::MAIN).unwrap();
        assert_eq!(main.face_list(), &[main_face]);
        assert_eq!(main.edge_list().len(), 4);
        assert_eq!(main.vertex_list().len(), 4);
        // an id past the model's slots is the same defect
        let e = model
            .delete_primitive_faces(BrepId::from_index(99), &[main_face])
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(
            e.primitive_failure(),
            Some(&PrimitiveFailure::Defect { why: NO_BREP })
        );
        assert_eq!(
            model.brep(PrimitiveModel::MAIN).unwrap().face_list(),
            &[main_face]
        );
    }

    #[test]
    fn unlock_mark_with_nonexistent_or_multiple_locks() {
        let mut kernel = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut kernel,
            Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let mut model = PrimitiveModel::new(&mut kernel, brep);

        assert!(model
            .unlock_mark(PrimitiveModel::MAIN, MarkType::Mark)
            .is_ok());

        let m1 = model
            .lock_mark(PrimitiveModel::MAIN, MarkType::Mark.code())
            .unwrap();
        let m2 = model
            .lock_mark(PrimitiveModel::MAIN, MarkType::Mark2.code())
            .unwrap();
        assert_ne!(m1, m2);
        assert!(model.k.context.is_mark_locked(m1));
        assert!(model.k.context.is_mark_locked(m2));

        assert!(model.unlock_mark(PrimitiveModel::MAIN, m1).is_ok());
        assert!(!model.k.context.is_mark_locked(m1));
        assert!(model.k.context.is_mark_locked(m2));

        assert!(model.unlock_mark(PrimitiveModel::MAIN, m2).is_ok());
        assert!(!model.k.context.is_mark_locked(m2));
        assert!(model.unlock_mark(PrimitiveModel::MAIN, m2).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
