
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_cone};

    #[test]
    fn a_trim_curve_charges_for_extracting_its_bezier_spans() {
        use crate::nurbs::crv_basic::Curve;
        use crate::nurbs::math::{CPoint, NOW};

        const SPANS: u32 = 32;
        let points = (0..=SPANS)
            .map(|x| CPoint::new(f64::from(x), 0.0, 0.0, NOW))
            .collect();
        let knots = [0.0]
            .into_iter()
            .chain((0..=SPANS).map(f64::from))
            .chain([f64::from(SPANS)])
            .collect();
        let trim = Curve::new(points, 1, knots).unwrap();
        let mut k = Kernel::default();
        // After extraction each axis-aligned span takes two polls: one for
        // the span and one for its single box. Extraction needs fuel too.
        k.set_cancel_token(crate::kernel::CancelToken::with_fuel(u64::from(2 * SPANS)));
        let error = nurb_boxes(&trim, true, || k.check_cancelled("trim test")).unwrap_err();
        assert!(error.is_out_of_fuel(), "{error}");
    }

    #[test]
    fn trim_preparation_polls_inside_one_loop() {
        use crate::topology::trimming_tools::create_uv_trim_curves;

        let mut k = Kernel::default();
        let mut body = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let face = body.face_list()[0];
        create_uv_trim_curves(&k, &mut body, face).unwrap();
        k.set_cancel_token(crate::kernel::CancelToken::after_polls(2));
        let error = trim_boxes_impl(&k, &body, face, true, || {
            k.check_cancelled("query::contact::penetration")
        })
        .unwrap_err();
        assert!(error.is_cancelled(), "{error}");
    }

    #[test]
    fn plane_depth_sample_encloses_rounding_after_cancellation() {
        use crate::geom::{extent2d::Extent2d, vector2d::Vec2};

        let travel = 1e12;
        let plane = Plane::new(
            Point3::new(-travel, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0 + f64::EPSILON, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 2.0 * travel, 1.0),
        );
        let uv = Point2::new(travel, 0.0);
        let evaluated = plane.evaluate_point(uv);
        let error = plane_sample_error(&plane, uv, evaluated);
        let displacement = (evaluated.x - travel * f64::EPSILON).abs();
        assert!(displacement > 1e-5 && error >= displacement && error < 1e-3);
    }

    #[test]
    fn slab_depth_witness_cannot_skip_an_off_centre_void() {
        use crate::boolean::api_brep::boolean_difference;

        let mut k = Kernel::default();
        let mut solid = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let outer = [
            (Vec3::X, 0.0, 10.0),
            (Vec3::Y, 0.0, 10.0),
            (Vec3::Z, 0.0, 10.0),
        ];
        let prepared = Prepared::for_depth(&k, &solid, Point3::ZERO).unwrap();
        let query = BrepQuery::of_brep(&solid);
        let slabs = depth_slabs(&k, &mut solid, &prepared, &query, &outer, 1e-5, 1e-4)
            .unwrap()
            .unwrap();
        let (lo, hi) = slab_point_depth(&slabs, Point3::new(1.0, 5.0, 5.0));
        assert!(lo <= 1.0 && hi >= 1.0 && hi - lo < 1e-6, "[{lo}, {hi}]");
        let (_, outside) = slab_point_depth(&slabs, Point3::new(-1.0, 5.0, 5.0));
        assert!((-1.0..-0.999999).contains(&outside), "{outside}");

        let void = create_box(&mut k, Point3::new(1.0, 1.0, 1.0), 2.0, 2.0, 2.0).unwrap();
        let mut hollow = boolean_difference(&mut k, solid, void).unwrap();
        let prepared = Prepared::for_depth(&k, &hollow, Point3::ZERO).unwrap();
        let query = BrepQuery::of_brep(&hollow);
        assert!(
            depth_slabs(&k, &mut hollow, &prepared, &query, &outer, 1e-5, 1e-4)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_shallow_taper_does_not_have_a_constant_radial_depth() {
        let mut k = Kernel::default();
        let base = 4.0;
        let top = base - 1e-7;
        let height = 1e7;
        let body = create_cone(&mut k, Point3::ZERO, base, top, height).unwrap();
        let prepared = Prepared::new(&k, &body, Point3::ZERO).unwrap();
        let face = prepared
            .faces
            .iter()
            .find(|f| matches!(f.surface.kind(), SurfaceKind::Cone(c) if c.is_cylinder() && c.semi_angle_deg() != 0.0))
            .unwrap();
        assert_eq!(body.face_list().len(), 3);
        assert_eq!(body.edge_list().len(), 3);
        assert_eq!(body.vertex_list().len(), 2);
        assert_eq!(body.shells().len(), 2);
        let outer = CylSpec {
            origin: Point3::ZERO,
            axis: Vec3::Z,
            u: Vec3::X,
            v: Vec3::Y,
            radius: base + 1.0,
            eps: 0.0,
        };
        // The narrow end is farther inside the enclosing cylinder than the base.
        assert!(cylindrical_depth(face, &[outer]) >= outer.radius - top);
    }

    #[test]
    fn thin_projected_ellipse_keeps_its_minor_radius_in_the_bound() {
        let minor = 1.1e-8;
        let (lo, hi) = ellipse_2d_radius_bounds([1.0, 0.0], [0.0, minor]);
        assert!(
            0.0 < lo && lo <= minor && hi >= 1.0 && hi.is_finite(),
            "radial bounds [{lo}, {hi}]"
        );
    }

    #[test]
    fn cylindrical_enclosure_polls_inside_the_face_hulls() {
        let mut k = Kernel::default();
        let mut body = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let prepared = Prepared::new(&k, &body, Point3::ZERO).unwrap();
        assert_eq!(prepared.faces.len(), 6);
        let cylinder = CylSpec {
            origin: Point3::ZERO,
            axis: Vec3::Z,
            u: Vec3::X,
            v: Vec3::Y,
            radius: 100.0,
            eps: 0.0,
        };
        // Its large cylinder encloses every face's piece. Counting only faces
        // leaves this budget unspent. Counting the pieces reaches cancellation.
        k.set_cancel_token(crate::kernel::CancelToken::after_polls(7));
        let error = body_inside_cylinder(&k, &mut body, &prepared, &cylinder, None).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
    }

    /// Two points 3, 4 and 12 apart along the axes are 13 apart; the bound is just below. At
    /// 1e155 the square is past the largest number, at 2e-162 it is below the smallest: the
    /// bound stays below the distance there too (it was infinite, and 2.2e-162).
    #[test]
    fn the_distance_of_boxes_is_never_above_it() {
        let point = |x: f64, y: f64, z: f64| ([x, y, z], [x, y, z]);
        let origin = point(0.0, 0.0, 0.0);
        let d = boxes_apart(origin, point(3.0, 4.0, 12.0));
        assert!(d <= 13.0 && d > 13.0 - 1e-12, "{d}");
        let d = boxes_apart(point(1.0, 1.0, 1.0), ([0.0; 3], [2.0; 3]));
        assert!(d == 0.0, "{d}");
        let d = boxes_apart(origin, point(1e155, 0.0, 0.0));
        assert!(d <= 1e155 && d > 0.999_999e155, "{d:e}");
        let d = boxes_apart(origin, point(0.0, 2e-162, 0.0));
        assert!(d <= 2e-162 && d > 1.999_999e-162, "{d:e}");
        let d = boxes_apart(origin, point(0.0, 0.0, 1e-200));
        assert!(d <= 1e-200 && d > 0.999_999e-200, "{d:e}");
    }

    #[test]
    fn radial_proof_failure_leaves_contact_undecided_but_preserves_cancellation() {
        let failure = SolidError::invalid_input(OP, "cylinder unavailable");
        assert_eq!(usable_radial_gap(Err(failure), 0.25), Ok(None));
        assert_eq!(usable_radial_gap(Ok(None), 0.25), Ok(None));
        assert_eq!(usable_radial_gap(Ok(Some(0.26)), 0.25), Ok(None));
        assert_eq!(usable_radial_gap(Ok(Some(0.25)), 0.25), Ok(Some(0.25)));
        for stop in [
            SolidError::cancelled(OP),
            SolidError::OutOfFuel {
                operation: OP,
                spent: 1,
                limit: 1,
            },
        ] {
            assert_eq!(usable_radial_gap(Err(stop.clone()), 0.25), Err(stop));
        }
    }

    #[test]
    fn depth_at_a_point_stops_projecting_at_the_work_limit() {
        let mut k = Kernel::default();
        let origin = Point3::new(0.0, 0.0, 0.0);
        let mut target = create_box(&mut k, origin, 10.0, 10.0, 10.0).unwrap();
        let prepared = Prepared::for_depth(&k, &target, origin).unwrap();
        assert_eq!(prepared.faces.len(), 6);
        let query = BrepQuery::of_brep(&target);
        let point = Point3::new(5.0, 5.0, 5.0);
        let mut tested = MAX_PAIRS;
        let (lower, upper) = signed_depth_at(
            &k,
            &mut target,
            &prepared,
            &query,
            point,
            1e-5,
            5.0,
            1e-4,
            1e-3,
            &mut tested,
        )
        .unwrap();
        assert_eq!(tested, MAX_PAIRS);
        assert!(lower <= 0.0 && upper == f64::INFINITY, "[{lower}, {upper}]");

        tested = MAX_PAIRS - 1;
        let (lower, upper) = signed_depth_at(
            &k,
            &mut target,
            &prepared,
            &query,
            point,
            1e-5,
            5.0,
            1e-4,
            1e-3,
            &mut tested,
        )
        .unwrap();
        assert_eq!(tested, MAX_PAIRS);
        // Every face centre is 5 mm away. A projected face supplies an upper
        // bound, but proving a positive lower bound needs all six faces.
        assert!(
            lower <= 0.0 && (5.0..5.0 + 1e-12).contains(&upper),
            "[{lower}, {upper}]"
        );
    }

    #[test]
    fn contact_parallel_box_faces_close_the_lower_bound_before_one_thousand_pairs() {
        let mut k = Kernel::default();
        let mut a = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let mut b = create_box(&mut k, Point3::new(10.005, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        assert!(is_manifold_solid(&a).unwrap());
        assert!(is_manifold_solid(&b).unwrap());
        let origin = common_origin(&k, &a, &b).unwrap();
        let pa = Prepared::new(&k, &a, origin).unwrap();
        let pb = Prepared::new(&k, &b, origin).unwrap();
        // The two x intervals end at 10 and start at 10.005; y and z overlap.
        // Their least boundary distance is therefore 10.005 - 10 = 0.005 mm.
        let (lower, _, _, done) = bracket(&k, &mut a, &pa, &mut b, &pb, 0.00346, 999, &|lo, _| {
            lo > 0.00346
        })
        .unwrap();
        assert!(done, "the pair limit was reached");
        assert!((lower - 0.005).abs() < 1e-9, "lower={lower}");
        assert_eq!(
            meets(&k, &mut a, &mut b, 0.00346).unwrap().verdict,
            Verdict::No
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
