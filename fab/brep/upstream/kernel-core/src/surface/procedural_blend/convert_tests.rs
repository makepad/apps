
    use super::*;

    /// A one-degree cone reads back as the axis, radius and semi-angle it was built with.
    /// A placement the patch does not lie on contributes no surface.
    #[test]
    fn a_one_degree_cone_keeps_the_axis_it_was_built_with() {
        use crate::nurbs::knots::Side;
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
            ..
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
            None,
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
            ..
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
            None,
        )
        .unwrap();
        let AnalyticSupport::Cylinder { placement, radius } = AnalyticSupport::of(&back).unwrap()
        else {
            panic!("the support did not read back as a cylinder");
        };
        assert!((placement.origin() - cyl_origin).length() < 1e-9);
        assert!((radius - 28.5).abs() < 1e-9);

        // SolidCraft #26082: a cylinder whose sweep starts 90° from its placement's x-axis
        // must round-trip with consistent STEP points and NURBS normals (not 90° out of phase).
        let rot_origin = Point3::new(18.8, 5.55, 1.75);
        let rot_x = Point3::new(0.0, 0.0, 1.0);
        let rot_y = Point3::new(1.0, 0.0, 0.0);
        let rot_z = rot_x.cross(rot_y);
        let mut rot_cyl = Cone::new_cylinder_bounded(
            rot_origin, rot_x, rot_y, 0.85, 90.0, 270.0, 3.0, false, false, false,
        );
        rot_cyl.make_nurb(&k).unwrap();
        let rot_surf = Surface::from(rot_cyl);
        let rec = nurbs_record(&k, &rot_surf, 1, true).unwrap();
        let SupportRecord::Nurbs {
            kind: SupportKindRecord::Cylinder,
            form,
            revolution: Some(revolution),
            ..
        } = rec
        else {
            panic!("quarter-rotated cylinder was not stored with its revolution record");
        };
        let back = surface_of_support(
            &k,
            SupportKindRecord::Cylinder,
            surface_of(&form).unwrap(),
            Some(&revolution),
            None,
        )
        .unwrap();
        let dom = surface_of(&form).unwrap().natural_uv_domain();
        for fu in [0.1, 0.5, 0.9] {
            let uv = dom.evaluate(fu, 0.5);
            let pt = back.evaluate_point(&k, uv).unwrap();
            let n = back
                .evaluate_normal(&k, uv, Side::Right, Side::Right)
                .unwrap();
            let radial = (pt - rot_origin) - rot_z * (pt - rot_origin).dot(rot_z);
            let unit_radial = radial / radial.length();
            assert!(
                n.dot(unit_radial).abs() > 0.999_999,
                "quarter-rotated cylinder normal disagrees with point: dot={}",
                n.dot(unit_radial)
            );
        }
    }

    /// SolidCraft #24772: a wide planar patch (such as a ±2000 or asymmetric [1000, 5000] sheet
    /// tilted at 60°) keeps the exact placement and parameter scales it was built with when
    /// round-tripped through a support record, and refuses a forged placement that disagrees
    /// with its NURBS form.
    #[test]
    fn a_wide_plane_keeps_the_placement_it_was_built_with() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let x_dir = Point3::new(0.0, 0.0, -1.0);
        let y_dir = Point3::new(-0.866_025_403_784_438_6, 0.500_000_000_000_000_1, 0.0);
        let normal = x_dir.cross(y_dir);
        let origin = normal * 2.5;
        for dom in [
            Extent2d::from_points(Point2::new(-2000.0, -2000.0), Point2::new(2000.0, 2000.0)),
            Extent2d::from_points(Point2::new(1000.0, 1000.0), Point2::new(5000.0, 5000.0)),
        ] {
            let mut pl = Plane::new(origin, x_dir, y_dir, Vec2::new(1.0, 1.0), &dom);
            pl.make_nurb().unwrap();
            let built_pos = *pl.position();
            let built_scale = pl.uv_scale();
            let surface = Surface::from(pl);
            let rec = nurbs_record(&k, &surface, 1, true).unwrap();
            let SupportRecord::Nurbs {
                kind,
                form,
                revolution: None,
                plane: Some(stored_plane),
            } = rec
            else {
                panic!("the plane was not stored: {rec:?}");
            };
            assert_eq!(kind, SupportKindRecord::Plane);
            let back = surface_of_support(
                &k,
                SupportKindRecord::Plane,
                surface_of(&form).unwrap(),
                None,
                Some(&stored_plane),
            )
            .unwrap();
            let AnalyticSupport::Plane {
                placement,
                uv_scale,
                ..
            } = AnalyticSupport::of(&back).unwrap()
            else {
                panic!("the support did not read back as a plane");
            };
            assert_eq!(placement.origin(), built_pos.origin());
            assert_eq!(placement.x_axis(), built_pos.x_axis());
            assert_eq!(placement.y_axis(), built_pos.y_axis());
            assert_eq!(uv_scale, built_scale);

            let nurbs = surface_of(&form).unwrap();
            let mut forged = stored_plane;
            forged.origin[0] += 1.0;
            let refused = proved_plane(&k, &nurbs, SupportKindRecord::Plane, &forged).unwrap();
            assert!(refused.is_none(), "a forged plane placement was accepted");
        }
    }

    /// The key of a record is its text's digest: the same record and kind give the same key,
    /// another kind or one changed double another, and a kernel that keeps no memo none.
    #[test]
    fn a_proof_key_is_the_digest_of_the_records_text() {
        let mut k = Kernel::default();
        let a = proof_key(&k, PROOF_PROCEDURAL, &[1.0_f64, 2.0]);
        assert!(a.is_some());
        assert_eq!(a, proof_key(&k, PROOF_PROCEDURAL, &[1.0_f64, 2.0]));
        assert_ne!(a, proof_key(&k, PROOF_EXACT, &[1.0_f64, 2.0]));
        assert_ne!(
            a,
            proof_key(
                &k,
                PROOF_PROCEDURAL,
                &[1.0_f64, f64::from_bits(2.0_f64.to_bits() + 1)]
            )
        );
        k.memoize_curve_caches = false;
        assert_eq!(proof_key(&k, PROOF_PROCEDURAL, &[1.0_f64, 2.0]), None);
    }

    /// solidcore#3551: a record whose text is megabytes long (a dense offset sheet's) is proved
    /// once and found again, where its text key was larger than the old 8 MiB cap and never kept.
    #[test]
    fn a_record_of_megabytes_is_proved_once() {
        let k = Kernel::default();
        // 10 MiB of debug text ("0.1, " two million times), past the old cap on its own
        let record = vec![0.1_f64; 1 << 21];
        let mut proofs = 0;
        let first = proved_remembered(&k, PROOF_PROCEDURAL, &record, || {
            proofs += 1;
            Ok(0.25)
        })
        .unwrap();
        let again = proved_remembered(&k, PROOF_PROCEDURAL, &record, || {
            proofs += 1;
            Ok(0.5)
        })
        .unwrap();
        assert_eq!((first, again, proofs), (0.25, 0.25, 1));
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
