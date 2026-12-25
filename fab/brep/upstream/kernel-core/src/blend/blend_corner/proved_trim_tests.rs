
    use super::*;
    use crate::curve::curve::CurveKind;
    use crate::curve::line::Line;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NlSurface;
    use crate::surface::plane::Plane;

    fn spline(points: &[[f64; 3]], dim: u64) -> BSplineCurve {
        let degree = points.len() - 1;
        let pw = points
            .iter()
            .map(|p| CPoint::new(p[0], p[1], p[2], 1.0))
            .collect();
        let mut knots = vec![0.0; degree + 1];
        knots.extend(vec![1.0; degree + 1]);
        BSplineCurve::from_nurb(NlCurve::new(pw, degree, knots).unwrap(), dim, false)
    }

    /// `S(u, v) = (u, v, u^2 / 2)` over the unit square.
    fn trough() -> Surface {
        let rows = [[0.0, 0.0], [0.5, 0.0], [1.0, 0.5]]
            .iter()
            .map(|&[x, z]| vec![CPoint::new(x, 0.0, z, 1.0), CPoint::new(x, 1.0, z, 1.0)])
            .collect();
        let net = NlSurface::new(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// The edge `(t, 1/2, 3 z t (1 - t)^2)` stands `4 z / 9` over the plane's trim
    /// `(t, 1/2)` at `t = 1/3`, and less at both ends and the middle. The gap proved is
    /// that largest distance, not a sample's; past the tolerance it is not proved.
    #[test]
    fn a_trim_s_gap_is_its_largest_distance_and_is_not_proved_past_the_tolerance() {
        let k = Kernel::default();
        let tol = 1e-5;
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let trim = Curve::from(Line::from_points(
            Point3::new(0.0, 0.5, 0.0),
            Point3::new(1.0, 0.5, 0.0),
            2,
        ));
        let edge = |peak: f64| {
            let z = 2.25 * peak;
            Curve::from(spline(
                &[
                    [0.0, 0.5, 0.0],
                    [1.0 / 3.0, 0.5, z],
                    [2.0 / 3.0, 0.5, 0.0],
                    [1.0, 0.5, 0.0],
                ],
                3,
            ))
        };
        let gap = proved_trim_gap(&k, &plane, &trim, &edge(0.9 * tol), ivl, tol)
            .unwrap()
            .unwrap();
        assert!((0.9 * tol..=tol).contains(&gap), "{gap}");
        let over = edge(1.1 * tol);
        for t in [0.0, 0.5, 1.0] {
            assert!(over.evaluate_point(&k, t).unwrap().z < tol);
        }
        assert_eq!(
            proved_trim_gap(&k, &plane, &trim, &over, ivl, tol).unwrap(),
            None
        );
    }

    /// A control point past a side of the domain is put on the side; the others stay.
    #[test]
    fn a_fitted_trim_is_held_in_the_domain_by_its_control_points() {
        let mut trim = spline(
            &[
                [0.0, 1.0, 0.0],
                [-1e-6, 0.7, 0.0],
                [0.2, 0.3, 0.0],
                [0.4, -1e-9, 0.0],
            ],
            2,
        );
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        held_in_domain(&mut trim, &domain).unwrap();
        let (points, _) = trim.control_polygon().unwrap();
        assert_eq!(
            points,
            vec![
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.0, 0.7, 0.0),
                Point3::new(0.2, 0.3, 0.0),
                Point3::new(0.4, 0.0, 0.0),
            ]
        );
    }

    /// `S(u, v) = (v (2u - 1), v, v + u^2 v^2)` over the unit square: a fan that collapses to
    /// the origin along `v = 0`, a pole.
    fn fan() -> Surface {
        // the Bezier points of x = 2uv - v, y = v, z = v + u^2 v^2 at (i/2, j/2) blossoms
        let point = |i: usize, j: usize| {
            let (u, v) = (i as f64 / 2.0, j as f64 / 2.0);
            // u^2 blossoms to 0, 0, 1 and v^2 to 0, 0, 1 at i, j = 0, 1, 2
            let (uu, vv) = ([0.0, 0.0, 1.0][i], [0.0, 0.0, 1.0][j]);
            CPoint::new(2.0 * u * v - v, v, v + uu * vv, 1.0)
        };
        let rows = (0..3)
            .map(|i| (0..3).map(|j| point(i, j)).collect())
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = NlSurface::new(rows, 2, 2, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// SolidCraft #28481: an edge that runs into the fan's pole along its iso line
    /// `u = 0.6`, `S(0.6, 1 - t)`. Its trim is that line to its end: the end's foot, the pole,
    /// takes the `u` the trim arrives with, not one the solve drifts to along the pole, and
    /// the trim runs along no part of the pole.
    #[test]
    fn an_edge_into_a_pole_lifts_to_a_trim_that_arrives_on_its_own_line() {
        let k = Kernel::default();
        let tol = 1e-6;
        // (0.2 v, v, v + 0.36 v^2) at v = 1 - t, a quadratic: its Bezier points
        let edge = Curve::from(spline(
            &[[0.2, 1.0, 1.36], [0.1, 0.5, 0.5], [0.0, 0.0, 0.0]],
            3,
        ));
        let trim = lifted_trim(&k, &fan(), &edge, tol).unwrap().unwrap();
        let CurveKind::BSpline(fitted) = trim.kind() else {
            panic!("a fitted trim is a B-spline");
        };
        let (points, _) = fitted.control_polygon().unwrap();
        for p in &points {
            assert!((p.x - 0.6).abs() < 1e-9, "{points:?}");
        }
        let end = trim.evaluate_point(&k, 1.0).unwrap();
        assert!(end.y.abs() < 1e-9, "{end:?}");
    }

    /// The curve `S(t, 0.2 + 0.6 t)` runs across the trough from one side of it to the
    /// other, off every iso line. Its trim is `(t, 0.2 + 0.6 t)`, and is proved on it; the
    /// same curve stood 1e-3 over the trough has no trim within 1e-6.
    #[test]
    fn a_curve_across_a_surface_lifts_to_a_trim_proved_on_it() {
        let k = Kernel::default();
        let tol = 1e-6;
        let surface = trough();
        let across = |lift: f64| {
            Curve::from(spline(
                &[[0.0, 0.2, lift], [0.5, 0.5, lift], [1.0, 0.8, 0.5 + lift]],
                3,
            ))
        };
        let edge = across(0.0);
        let trim = lifted_trim(&k, &surface, &edge, tol).unwrap().unwrap();
        for t in [0.0, 0.25, 0.5, 1.0] {
            let uv = trim.evaluate_point(&k, t).unwrap();
            assert!((uv.x - t).abs() < 1e-9 && (uv.y - (0.2 + 0.6 * t)).abs() < 1e-9);
        }
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let gap = proved_trim_gap(&k, &surface, &trim, &edge, ivl, tol).unwrap();
        assert!(gap.is_some_and(|g| g <= tol), "{gap:?}");
        assert!(lifted_trim(&k, &surface, &across(1e-3), tol)
            .unwrap()
            .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
