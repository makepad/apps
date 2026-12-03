
    use super::*;

    /// A one-degree cone reads back as the axis, radius and semi-angle it was built with.
    /// A placement the patch does not lie on contributes no surface.
    #[test]
    fn a_one_degree_cone_keeps_the_axis_it_was_built_with() {
        use crate::surface::cone::Cone;
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        let origin = Point3::new(1000.0, 500.0, 40.0);
        let mut cone = Cone::new_bounded(
            origin,
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            28.5,
            33.0,
            0.0,
            1.0,
            8.0,
            false,
            false,
            false,
        );
        cone.make_nurb(&k).unwrap();
        let built = cone.rev.position.origin();
        let want_radius = cone.base_radius;
        let want_angle = cone.semi_angle_deg;
        let want_x = cone.rev.position.x_axis();
        let surface = Surface::from(cone);
        let rec = nurbs_record(&k, &surface, 1, true).unwrap();
        let SupportRecord::Nurbs {
            kind,
            form,
            revolution: Some(revolution),
        } = rec
        else {
            panic!("the cone was not stored");
        };
        assert_eq!(kind, SupportKindRecord::Cone);
        let back = surface_of_support(
            &k,
            SupportKindRecord::Cone,
            surface_of(&form).unwrap(),
            Some(&revolution),
        )
        .unwrap();
        let read = AnalyticSupport::of(&back).unwrap();
        let AnalyticSupport::Cone {
            placement,
            base_radius,
            semi_angle_deg,
        } = read
        else {
            panic!("the support did not read back as a cone");
        };
        assert!(
            (placement.origin() - built).length() < 1e-9,
            "origin moved from {built:?} to {:?}",
            placement.origin()
        );
        assert!(
            (placement.x_axis() - want_x).length() < 1e-9,
            "x axis moved to {:?}",
            placement.x_axis()
        );
        assert!((base_radius - want_radius).abs() < 1e-9);
        assert!((semi_angle_deg - want_angle).abs() < 1e-9);
        let nurbs = surface_of(&form).unwrap();
        let mut forged = revolution;
        forged.origin[0] += 1.0;
        let refused = proved_revolution(&k, &nurbs, SupportKindRecord::Cone, &forged).unwrap();
        assert!(
            refused.is_none(),
            "a centre the patch does not lie on was used"
        );

        // A one-degree cylinder: semi-angle 0, the same placement and radius.
        let mut cylinder = Cone::new_cylinder_bounded(
            origin,
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            28.5,
            0.0,
            1.0,
            8.0,
            false,
            false,
            false,
        );
        cylinder.make_nurb(&k).unwrap();
        let cyl_origin = cylinder.rev.position.origin();
        let cyl = Surface::from(cylinder);
        let rec = nurbs_record(&k, &cyl, 1, true).unwrap();
        let SupportRecord::Nurbs {
            kind,
            form,
            revolution: Some(revolution),
        } = rec
        else {
            panic!("the cylinder was not stored");
        };
        assert_eq!(kind, SupportKindRecord::Cylinder);
        assert_eq!(revolution.semi_angle_deg, 0.0);
        let back = surface_of_support(
            &k,
            SupportKindRecord::Cylinder,
            surface_of(&form).unwrap(),
            Some(&revolution),
        )
        .unwrap();
        let AnalyticSupport::Cylinder { placement, radius } = AnalyticSupport::of(&back).unwrap()
        else {
            panic!("the support did not read back as a cylinder");
        };
        assert!((placement.origin() - cyl_origin).length() < 1e-9);
        assert!((radius - 28.5).abs() < 1e-9);
    }

    /// The memo keeps keys up to its cap, starts again empty when the next key would pass it,
    /// and keeps no key larger than the cap on its own, so no such allocation outlives the call.
    #[test]
    fn the_recertify_memo_keeps_no_key_larger_than_its_cap() {
        let mut memo = RecertifyMemo::default();
        memo.remember("a".repeat(6), 1.0, 10);
        memo.remember("b".repeat(4), 2.0, 10);
        assert_eq!(
            (memo.len(), memo.bytes),
            (2, 10),
            "two keys fill the cap exactly"
        );
        memo.remember("c".repeat(3), 3.0, 10);
        assert_eq!(
            (memo.len(), memo.bytes),
            (1, 3),
            "a key past the cap starts the memo again"
        );
        assert_eq!(memo.bounds.get("ccc"), Some(&3.0));
        memo.remember("d".repeat(11), 4.0, 10);
        assert_eq!(
            (memo.len(), memo.bytes),
            (1, 3),
            "a key larger than the cap is not kept"
        );
        assert_eq!(memo.bounds.get("d".repeat(11).as_str()), None);
    }

    /// The record conversion's named causes keep the status of the phrase causes they replaced
    /// (a site whose status differs from the cause's own keeps it through `with_status`), with
    /// the kind their condition is: the caller's blend, curve or surface, or a surface kind the
    /// conversion has no code for.
    #[test]
    fn the_record_conversion_causes_keep_the_status_they_replaced() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::ErrorKind;
        let no_nurb = Failure::new(OP_TO, SurfaceFailure::NoNurb)
            .with_status(SM_ERR)
            .into_error();
        let samples = [
            (
                no_nurb,
                SurfaceFailure::NoNurb,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SolidError::surface(OP_TO, SurfaceFailure::CurveWithoutNurb),
                SurfaceFailure::CurveWithoutNurb,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SolidError::surface(OP_TO, SurfaceFailure::CurveDimensionTooLarge),
                SurfaceFailure::CurveDimensionTooLarge,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                SolidError::surface(OP_CORNER_TO, SurfaceFailure::NoBSplineForm),
                SurfaceFailure::NoBSplineForm,
                SM_ERR,
                ErrorKind::Unsupported,
            ),
        ];
        for (typed, failure, code, kind) in samples {
            assert_eq!(typed.sm_status(), Some(code), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert!(!typed.is_defect(), "{typed:?}");
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

    /// The rebuild refusal keeps the face and status the bare status named, and the rebuild's
    /// own error as its cause.
    #[test]
    fn the_rebuild_refusal_keeps_its_face_and_cause() {
        use crate::error::surface::SurfaceFailure;
        let face = EntityRef::Face(FaceId::from_index(3));
        let why = SolidError::invalid_input(OP_FROM, "its parametrization is singular");
        let typed = Failure::new(OP_FACE, SurfaceFailure::RecordDoesNotRebuild)
            .at(face)
            .caused_by(why.clone())
            .into_error();
        let before = SolidError::Upstream {
            operation: OP_FACE,
            code: crate::error::SM_ERR_INVALID_INPUT,
            entity: Some(face),
        };
        assert_eq!(typed.sm_status(), before.sm_status());
        assert_eq!(typed.upstream_status(), before.upstream_status());
        assert_eq!(typed.kind(), before.kind());
        assert_eq!(typed.operation(), before.operation());
        assert_eq!(typed.entity(), Some(face));
        assert_eq!(typed.is_status_answer(), before.is_status_answer());
        assert_eq!(typed.cause(), Some(&why));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
