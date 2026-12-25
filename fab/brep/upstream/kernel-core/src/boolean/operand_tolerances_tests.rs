
    use super::*;

    /// A result's widest tolerance is covered, by a thousandth of it, where the coarser operand's
    /// tolerance allows it, whichever operand that is; between operands as fine as the result, or
    /// past what the coarser allows, it stays for the check to refuse.
    #[test]
    fn a_tolerance_the_coarser_operand_allows_is_covered() {
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let plain = create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let mut coarse = brep_copy(&mut k, &plain).unwrap();
        crate::topology::brep::p2::set_tolerance(&k, &mut coarse, 1e-3, true, true).unwrap();
        let mut wide = brep_copy(&mut k, &plain).unwrap();
        let e = wide.edges().ids().next().unwrap();
        edge::set_tolerance(&mut wide, e, 0.04, true, true).unwrap();
        let before = wide.tolerance();
        CoarserTolerance::of([&plain, &plain])
            .cover(&k, &mut wide)
            .unwrap();
        CoarserTolerance(3.9e-5).cover(&k, &mut wide).unwrap();
        assert_eq!(wide.tolerance().to_bits(), before.to_bits());
        // A vertex past the limit whose ball reaches nothing else is not refused: left as it is.
        let mut excused = brep_copy(&mut k, &plain).unwrap();
        let v = excused.vertices().ids().next().unwrap();
        vertex::set_tolerance(&mut excused, v, 0.015, true, false).unwrap();
        CoarserTolerance::of([&plain, &coarse])
            .cover(&k, &mut excused)
            .unwrap();
        assert_eq!(excused.tolerance().to_bits(), before.to_bits());
        for operands in [[&plain, &coarse], [&coarse, &plain]] {
            let mut r = brep_copy(&mut k, &wide).unwrap();
            CoarserTolerance::of(operands).cover(&k, &mut r).unwrap();
            assert!(
                r.tolerance() > 4e-5 && r.tolerance() < 5e-5,
                "{}",
                r.tolerance()
            );
        }
        // An edge that came in just under its own body's limit, and is a hair past it once its
        // trims are made: covered, though neither operand is coarser than the result.
        let mut raised = brep_copy(&mut k, &wide).unwrap();
        CoarserTolerance(4e-5 / (1.0 + 2e-5))
            .cover(&k, &mut raised)
            .unwrap();
        assert!(raised.tolerance() > 4e-5, "{}", raised.tolerance());
        let mut own = brep_copy(&mut k, &plain).unwrap();
        let limit = LARGE_SMALL_SIZE_RATIO * own.tolerance();
        edge::set_tolerance(&mut own, e, limit * (1.0 + 2e-5), true, true).unwrap();
        CoarserTolerance::of([&plain, &plain])
            .cover(&k, &mut own)
            .unwrap();
        assert!(own.tolerance() > before, "{}", own.tolerance());
    }

    /// Parallel supports inside the native coincidence reach must not shrink
    /// an operand's tolerance. A gap past that reach still resolves a thin cut.
    #[test]
    fn parallel_support_features_respect_native_coincidence() {
        let mut k = Kernel::default();
        for gap in [-1.5e-9, -5e-10, 0.0, 5e-10, 1.5e-9, 5e-9, 2e-5] {
            let mut a =
                crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 0.6, 0.4, 0.25)
                    .unwrap();
            let mut b = crate::primitive::api_primitives::create_box(
                &mut k,
                Point3::new(0.0, gap, 0.0),
                0.6,
                0.4,
                0.25,
            )
            .unwrap();
            let separation = distinct_parallel_planes(&k, &a, &b).unwrap();
            if gap == 2e-5 {
                assert!((separation - gap).abs() < gamma(64));
            } else {
                // Remaining distinct support pairs are separated by at least
                // the box height, not the tolerated displacement of its sides.
                assert!(separation > 0.2);
                let before = (a.tolerance(), b.tolerance());
                matched_tolerances(&mut k, &mut a, &mut b).unwrap();
                assert_eq!((a.tolerance(), b.tolerance()), before);
            }
        }
    }

    #[test]
    fn a_fine_tool_does_not_prevent_refining_the_stock_rim() {
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let at = Point3::new(100_000.0, -200_000.0, 50_000.0);
        let gap = 1.0 / 131_072.0;
        let fine_zone = 1e-7;
        let mut stock = create_cylinder(&mut k, at, 10_000.0, 30_000.0).unwrap();
        let mut tool =
            create_cylinder(&mut k, at + 15_000.0 * Point3::Z, 10_000.0 - gap, 15_000.0).unwrap();
        tightened(&mut k, &mut tool, fine_zone).unwrap();
        assert!(shortest_edge(&tool).unwrap() * FEATURE_MARGIN > stock.tolerance());

        matched_tolerances(&mut k, &mut stock, &mut tool).unwrap();
        // The rim rule budgets one quarter of the radial gap for the
        // intersection tolerance. The body zone is half of that.
        assert!(
            stock.tolerance() <= gap / 8.0,
            "stock zone {}, radial gap {gap}",
            stock.tolerance()
        );
        assert_eq!(tool.tolerance(), fine_zone);
    }

    /// #36208: 3 m from the origin two evaluations of a point can differ by 2^11 units in the
    /// last place of its largest coordinate, 2^11 * 2^-41 = 9.3e-10. Rims 1.07e-12 apart are one
    /// contact there, so no finer zone is tried: the match costs the polls of equal rims. Rims
    /// 1e-8 apart are two, as are rims 1.07e-12 apart about the origin, where the bound is
    /// 2^11 * 2^-51 = 9.1e-13.
    #[test]
    fn rims_closer_than_their_coordinates_resolve_are_one_contact() {
        use crate::kernel::CancelToken;
        use crate::primitive::api_primitives::create_cylinder;

        let filled = 2.500_000_000_001_071_6;
        let far = Point3::new(3028.95, 3251.2, 2392.875);
        let clearance = |at, radius| {
            let mut k = Kernel::default();
            let a = create_cylinder(&mut k, at, radius, 12.7).unwrap();
            let b = create_cylinder(&mut k, at, 2.5, 12.7).unwrap();
            distinct_circular_rims(&k, &a, &b).unwrap()
        };
        assert!(clearance(far, filled).is_infinite());
        assert!(clearance(far, 2.5).is_infinite());
        let wide = clearance(far, 2.5 + 1e-8);
        assert!((wide - 1e-8).abs() < 1e-11, "{wide:e}");
        let near = clearance(Point3::ZERO, filled);
        assert!((near - (filled - 2.5)).abs() < 1e-13, "{near:e}");

        let polls = |radius| {
            let mut k = Kernel::default();
            let mut a = create_cylinder(&mut k, far, radius, 12.7).unwrap();
            let mut b = create_cylinder(&mut k, far, 2.5, 12.7).unwrap();
            let zones = (a.tolerance(), b.tolerance());
            let counted = CancelToken::after_polls(u64::MAX);
            k.set_cancel_token(counted.clone());
            matched_tolerances(&mut k, &mut a, &mut b).unwrap();
            assert_eq!((a.tolerance(), b.tolerance()), zones);
            counted.polls().unwrap()
        };
        assert_eq!(polls(filled), polls(2.5));
    }

    #[test]
    fn the_rim_search_polls_even_when_the_centres_are_all_distinct() {
        use crate::error::SolidError;
        use crate::kernel::CancelToken;
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let a = create_cylinder(&mut k, Point3::ZERO, 2.0, 3.0).unwrap();
        let b = create_cylinder(&mut k, Point3::new(1.0, 0.0, 0.0), 2.0, 3.0).unwrap();
        // The build of the two lookups consumes one poll per edge. The next poll
        // must come from the search, even though no centre has a partner.
        let edges = a.edges().ids().count() + b.edges().ids().count();
        k.set_cancel_token(CancelToken::with_fuel(u64::try_from(edges).unwrap()));
        assert!(matches!(
            distinct_circular_rims(&k, &a, &b),
            Err(SolidError::OutOfFuel {
                operation: OP_DISTINCT_RIMS,
                ..
            })
        ));
    }

    /// Only the displaced diagonal corner has two distinct interior feet within
    /// the wide search band. A point on a single edge or its end keeps that contact.
    #[test]
    fn separate_drops_at_a_planar_corner_set_its_resolution() {
        let mut k = Kernel::default();
        let body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 70.0, 35.0, 0.3)
                .unwrap();
        let zone = 1e-5;
        let feature = |q| {
            let other = Balls {
                by_x: vec![(q, zone)],
                widest: zone,
            };
            distinct_corner_feet(&k, &body, &other, zone).unwrap()
        };
        let d = 2e-5;
        let diagonal = feature(Point3::new(d, d, 0.0));
        assert!((diagonal - d).abs() < 1e-10);
        assert!(feature(Point3::new(d, 0.0, 0.0)).is_infinite());
        assert!(feature(Point3::ZERO).is_infinite());
    }

    #[test]
    fn translating_a_planar_corner_keeps_its_distinct_drops() {
        let mut k = Kernel::default();
        let zone = 1e-5;
        // The spacing at 1e9 is 2^-23. This shift is represented exactly both
        // there and at zero and lies strictly inside the 2e-5 intersection band.
        let d = 167.0 / 8_388_608.0;
        for x in [0.0, 1e9] {
            let corner = Point3::new(x, 0.0, 0.0);
            let body =
                crate::primitive::api_primitives::create_box(&mut k, corner, 70.0, 35.0, 0.3)
                    .unwrap();
            let feature = |q| {
                let other = Balls {
                    by_x: vec![(q, zone)],
                    widest: zone,
                };
                distinct_corner_feet(&k, &body, &other, zone).unwrap()
            };
            assert!((feature(corner + Point3::new(d, d, 0.0)) - d).abs() < 1e-10);
            assert!(feature(corner + Point3::new(d, 0.0, 0.0)).is_infinite());
            // A corner actually off the plane must stay off it after translation.
            assert!(feature(corner + Point3::new(d, d, 1e-7)).is_infinite());
        }
    }

    #[test]
    fn displaced_plate_union_has_the_nine_analytic_boundary_faces() {
        use crate::boolean::api_brep::boolean_union_constrained;
        use crate::geom::tol::USE_DEFAULT;
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::primitive_creation::p1::PrimitiveCreation;
        use crate::topology::brep::{p1, p2::is_manifold_solid, p3::new_brep};
        use crate::topology::face::p4::vertices;
        use std::collections::BTreeSet;

        let mut k = Kernel::default();
        let d = 2e-5;
        let ring = |shift, z| {
            [
                Point3::new(shift, shift, z),
                Point3::new(70.0, 0.0, z),
                Point3::new(70.0, 35.0, z),
                Point3::new(0.0, 35.0, z),
            ]
        };
        let mut plate = |corners: [Point3; 4], height| {
            let curves = (0..4)
                .map(|i| {
                    Curve::from(create_line_segment(corners[i], corners[(i + 1) % 4]).unwrap())
                })
                .collect();
            let mut b = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
            PrimitiveCreation::new(b.infinite_region(), 0, true)
                .create_linear_sweep(&mut k, &mut b, curves, Point3::Z, height, true)
                .unwrap();
            b.refresh_cached_topology();
            b
        };
        let mut upper = plate(ring(0.0, 0.0), 0.3);
        let mut lower = plate(ring(d, -0.6), 0.6);
        sized_tolerances(&mut k, &mut upper, &mut lower).unwrap();
        matched_tolerances(&mut k, &mut upper, &mut lower).unwrap();
        let mut joined = boolean_union_constrained(&mut k, upper, lower).unwrap();
        update_tolerances_after_boolean(&mut k, &mut joined).unwrap();
        assert!(is_manifold_solid(&joined).unwrap());
        assert!(check_brep(&mut k, &mut joined, CheckLevel::Level2)
            .unwrap()
            .is_valid());

        // Top and bottom rings supply eight corners. The interface supplies the
        // two displaced corners and both ends of the exposed ledge. The far back
        // corner continues straight through the interface and has no vertex there.
        let upper = ring(0.0, 0.3);
        let lower = ring(d, -0.6);
        let ledge = [
            Point3::ZERO,
            Point3::new(70.0, 0.0, 0.0),
            Point3::new(d, d, 0.0),
            Point3::new(0.0, 35.0, 0.0),
        ];
        let points = [upper, lower, ledge].concat();
        // Faces are top, bottom, ledge, two upper walls, two lower walls,
        // and the unbroken right and back walls. Euler then gives 19 edges.
        let borders: [&[usize]; 9] = [
            &[0, 1, 2, 3],
            &[4, 5, 6, 7],
            &[8, 9, 10, 11],
            &[0, 1, 8, 9],
            &[0, 3, 8, 11],
            &[4, 5, 9, 10],
            &[4, 7, 10, 11],
            &[1, 2, 5, 6, 9],
            &[2, 3, 6, 7, 11],
        ];
        let mut expected: BTreeSet<Vec<usize>> =
            borders.into_iter().map(<[usize]>::to_vec).collect();
        let faces = p1::faces(&joined, None).unwrap();
        assert_eq!(
            (
                faces.len(),
                p1::edges(&joined, None).unwrap().len(),
                p1::vertices(&joined, None).unwrap().len()
            ),
            (9, 19, 12)
        );
        let accuracy = gamma(128) * 70.0;
        for f in faces {
            let Some(SurfaceKind::Plane(plane)) =
                joined.face(f).unwrap().surface.as_ref().map(Surface::kind)
            else {
                panic!("each boundary patch has an analytic plane");
            };
            let pos = plane.position();
            let normal = pos.z_axis();
            let mut boundary = BTreeSet::new();
            for id in vertices(&joined, f, None, false, None).unwrap() {
                let p = joined.vertex(id).unwrap().point;
                let i = points
                    .iter()
                    .position(|q| p.distance(*q) <= accuracy)
                    .expect("vertex on the designed boundary");
                // The designed vertices enclose the entire trimmed planar patch:
                // their signed distances test the surface as well as its polygon.
                assert!((points[i] - pos.origin()).dot(normal).abs() <= accuracy * normal.length());
                boundary.insert(i);
            }
            assert!(expected.remove(&boundary.into_iter().collect::<Vec<_>>()));
        }
        assert!(expected.is_empty());
        let volume = brep_volume_default(&k, &mut joined, 1e-8).unwrap();
        let want = 70.0 * 35.0 * 0.3 + (70.0 * 35.0 - (70.0 + 35.0) * d / 2.0) * 0.6;
        assert!((volume - want).abs() < 1e-8);
    }

    /// The unit ball about the origin does not hold (1, 2^-27, 0) (2^27 = 134 217 728): the point lies
    /// sqrt(1 + 2^-54) from the centre, but that rounds to 1, so a plain comparison of the
    /// computed distance takes it in. The enclosed distance keeps it out, and a point a
    /// rounding's width inside still counts.
    #[test]
    fn a_point_a_rounding_past_the_ball_is_not_in_it() {
        let at = Point3::new(0.0, 0.0, 0.0);
        let past = Point3::new(1.0, 1.0 / 134_217_728.0, 0.0);
        assert!(
            past.distance(at) <= 1.0,
            "the plain distance rounds into the ball"
        );
        assert!(!within(past, at, 1.0));
        assert!(within(Point3::new(1.0 - 1e-12, 0.0, 0.0), at, 1.0));
    }

    /// The window of balls near an x holds every ball whose point is within the widest
    /// tolerance of it, in the order of x, and leaves out the balls farther than twice it.
    #[test]
    fn the_balls_near_an_x_hold_every_ball_that_can_reach_it() {
        let ball = |x: f64, tol: f64| (Point3::new(x, 1.0, 2.0), tol);
        let balls = Balls {
            by_x: vec![
                ball(-1.0, 1e-5),
                ball(9.9998, 1e-5),
                ball(10.0, 1e-4),
                ball(10.0001, 1e-5),
                ball(10.5, 1e-5),
            ],
            widest: 1e-4,
        };
        let near: Vec<f64> = balls.near(10.00005).iter().map(|b| b.0.x).collect();
        assert_eq!(near, vec![10.0, 10.0001]);
        let near: Vec<f64> = balls.near(9.9999).iter().map(|b| b.0.x).collect();
        assert_eq!(near, vec![9.9998, 10.0, 10.0001]);
        assert!(balls.near(5.0).is_empty());
    }

    /// On the first try, `matched_tolerances` keeps `main`'s edge-length budget and leaves a
    /// default peer untouched when the sub-default operand has long edges; the `FaceLoopsTouch`
    /// retry helper `tighten_coarse_to_sub_default_finer` tightens the default peer to the
    /// finer operand's zone tolerance in both operand orders.
    #[test]
    fn matched_tolerances_keeps_default_peer_until_finer_retry_both_orders() {
        let mut k = Kernel::default();
        let make_pair = |k: &mut Kernel| {
            let mut fine = crate::primitive::api_primitives::create_box(
                k,
                Point3::new(0.0, 0.0, 0.0),
                0.1,
                0.1,
                0.3,
            )
            .unwrap();
            tightened(k, &mut fine, 1e-6).unwrap();
            let coarse = crate::primitive::api_primitives::create_box(
                k,
                Point3::new(-2.0, -2.0, 0.0),
                4.0,
                4.0,
                1.0,
            )
            .unwrap();
            (fine, coarse)
        };
        let (mut fine, mut coarse) = make_pair(&mut k);
        matched_tolerances(&mut k, &mut fine, &mut coarse).unwrap();
        assert_eq!(fine.tolerance(), 1e-6);
        assert_eq!(coarse.tolerance(), ZONE_TOL_3D);
        assert!(tighten_coarse_to_sub_default_finer(&mut k, &mut fine, &mut coarse).unwrap());
        assert_eq!(fine.tolerance(), 1e-6);
        assert_eq!(coarse.tolerance(), 1e-6);

        let (mut fine, mut coarse) = make_pair(&mut k);
        matched_tolerances(&mut k, &mut coarse, &mut fine).unwrap();
        assert_eq!(fine.tolerance(), 1e-6);
        assert_eq!(coarse.tolerance(), ZONE_TOL_3D);
        assert!(tighten_coarse_to_sub_default_finer(&mut k, &mut coarse, &mut fine).unwrap());
        assert_eq!(fine.tolerance(), 1e-6);
        assert_eq!(coarse.tolerance(), 1e-6);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
