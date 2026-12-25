
    use super::*;
    use crate::math::det;
    use crate::primitive::api_curves;

    fn wave(z: f64) -> BSplineCurve {
        let pts = [
            [0.0, 0.0],
            [4.0, 2.0],
            [6.0, -2.0],
            [8.0, 2.0],
            [10.0, 4.0],
            [12.0, 0.0],
        ]
        .map(|[x, y]| Point3::new(x, y, z));
        api_curves::create_curve(&pts).expect("curve")
    }

    #[test]
    fn extrude_and_ruled_succeed() {
        let mut c = wave(0.0);
        let s = create_extrude(&mut c, Vec3::new(0.0, 0.0, 1.0)).expect("extrude");
        assert!(s.gw_nurb().is_some());
        let err = create_extrude(&mut c, Vec3::new(0.0, 0.0, 0.0)).unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }));
        let r = create_ruled_surface(&wave(0.0), &wave(10.0)).expect("ruled");
        assert!(r.gw_nurb().is_some());
    }

    #[test]
    fn skin_needs_two_profiles() {
        let k = &Kernel::default();
        let one = [api_curves::create_circle(Point3::new(0.0, 0.0, 0.0), 5.0).expect("c")];
        assert!(matches!(
            create_skin(k, &one),
            Err(SolidError::InvalidInput { .. })
        ));
        let three = [0.0, 5.0, 10.0].map(|z| {
            api_curves::create_circle(Point3::new(0.0, 0.0, z), 5.0 - z / 5.0).expect("c")
        });
        assert!(create_skin(k, &three).is_ok());
    }

    /// Two segments 1000 long that pass each other halfway, 5e-7 to either side at their ends: an
    /// angle of 1e-9, whose cosine is 1 in double precision. Turned round to run apart from a
    /// common corner, or side by side, they do not cross.
    #[test]
    fn segments_at_a_very_small_angle_cross_halfway() {
        let line = |y0: f64, y1: f64| [Vec3::new(0.0, y0, 0.0), Vec3::new(1000.0, y1, 0.0)];
        let along = line(0.0, 0.0);
        assert!(segments_cross(along, line(5e-7, -5e-7), 1e-6));
        assert!(!segments_cross(along, line(0.0, 1e-6), 1e-6));
        assert!(!segments_cross(along, line(5e-7, 5e-7), 1e-6));
    }

    #[test]
    fn revolution_and_skin_primitive_validate_and_construct() {
        let o = Point3::new(0.0, 0.0, 0.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        assert!(matches!(
            create_surface_revolution(&mut Kernel::default(), None, o, x, 180.0),
            Err(SolidError::InvalidInput { .. })
        ));
        let c = wave(0.0);
        let mut revolution_kernel = Kernel::default();
        let surface =
            create_surface_revolution(&mut revolution_kernel, Some(&c), o, x, 180.0).unwrap();
        assert_eq!(surface.owner(), None);
        assert_eq!(
            surface
                .evaluate_point(
                    &revolution_kernel,
                    surface.natural_uv_domain_if_built().min()
                )
                .unwrap(),
            Point3::ZERO,
        );

        // two quadratic spans bending opposite ways meet C1 but not G2 (mirrored
        // normals): the whole profile is revolved, not its first span (upstream returned
        // the surface of [0, 1] only)
        let s_profile = api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
            points: &[
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 2.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(3.0, 2.0, 0.0),
            ],
            knots: &[0.0, 1.0, 2.0],
            knot_multiplicities: &[3, 1, 3],
            weights: None,
            degree: 2,
            form: crate::nurbs::b_spline_curve::p1::BSplineCurveForm::Unspecified,
        })
        .unwrap();
        let mut s_kernel = Kernel::default();
        let s = create_surface_revolution(&mut s_kernel, Some(&s_profile), o, x, 180.0).unwrap();
        let dom = s.natural_uv_domain_if_built();
        assert_eq!((dom.min().y, dom.max().y), (0.0, 2.0));
        let end = s.evaluate_point(&s_kernel, dom.max()).unwrap();
        assert!((end.x - 3.0).abs() < 1e-9, "{end:?}");
        assert!((det::hypot(end.y, end.z) - 2.0).abs() < 1e-9, "{end:?}");

        let mut k = Kernel::default();
        let a = Curve::from(wave(0.0));
        let b = Curve::from(wave(5.0));
        let ok = [Some(&a), Some(&b)];
        // the skin face is built and stitched (topology.brep_p4)
        let skin = create_skin_primitive(&mut k, &[1, 1], &ok, 3, true).expect("skin");
        assert_eq!(skin.side_faces.len(), 1);
        assert_eq!(skin.brep.edge_list().len(), 4);
        for (counts, degree) in [(&[1usize, 1][..], 0), (&[1, 1], 4), (&[2], 1), (&[1, 0], 1)] {
            assert!(matches!(
                create_skin_primitive(&mut k, counts, &ok, degree, true),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert!(matches!(
            create_skin_primitive(&mut k, &[1, 1], &[Some(&a), None], 1, false),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_skin_primitive(&mut k, &[1, 2], &ok, 1, false),
            Err(SolidError::InvalidInput { .. })
        ));
        // no faces: no cross sections to skin
        assert!(matches!(
            create_skin_from_faces(&mut k, &[], 3),
            Err(SolidError::InvalidInput { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
