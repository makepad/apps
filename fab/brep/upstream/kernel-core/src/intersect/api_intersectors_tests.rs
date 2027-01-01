
    use super::*;

    #[test]
    fn curve_plane_crossings_include_both_arc_ends_and_respect_the_interval() {
        use std::f64::consts::{PI, TAU};

        let k = Kernel::default();
        let circle = crate::eval::Curve::Circle {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 10.0,
        };
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 0.0, -1.0],
        };
        let intersect = |range| {
            let made = crate::curve::from_parameters::from_parameters(&k, &circle, range).unwrap();
            curve_plane_crossings(&k, &made.curve, &made.interval, &frame).unwrap()
        };
        // Both directions of the reported semicircle, including the roundoff of radians.
        for range in [[0.0, PI], [PI, TAU], [PI - 1e-15, TAU - 1e-15], [0.0, TAU]] {
            let mut hits = intersect(range);
            hits.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert_eq!(hits.len(), 2, "{range:?}: {hits:?}");
            for (hit, x) in hits.iter().zip([-10.0, 10.0]) {
                assert!((hit.x - x).abs() < 1e-9 && hit.y.abs() < 1e-9, "{hit:?}");
            }
        }
        assert!(intersect([0.1, PI - 0.1]).is_empty());
        let hits = intersect([0.0, PI / 2.0]);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!((hits[0].x - 10.0).abs() < 1e-9);
    }

    #[test]
    fn curve_plane_crossings_find_interior_contacts_but_not_coplanar_ranges() {
        use std::f64::consts::PI;

        let k = Kernel::default();
        let xy = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let circle = crate::eval::Curve::Circle {
            frame: xy.clone(),
            radius: 10.0,
        };
        let made = crate::curve::from_parameters::from_parameters(&k, &circle, [0.0, PI]).unwrap();
        let intersect = |y| {
            curve_plane_crossings(
                &k,
                &made.curve,
                &made.interval,
                &Frame {
                    origin: [0.0, y, 0.0],
                    x_axis: [1.0, 0.0, 0.0],
                    y_axis: [0.0, 0.0, -1.0],
                },
            )
            .unwrap()
        };
        let hits = intersect(6.0);
        assert_eq!(hits.len(), 2, "{hits:?}");
        for (hit, x) in hits.iter().zip([8.0, -8.0]) {
            assert!((hit.x - x).abs() < 1e-7 && hit.y.abs() < 1e-9, "{hit:?}");
        }
        let tangent = intersect(10.0);
        assert_eq!(tangent.len(), 1, "{tangent:?}");
        assert!(tangent[0].x.abs() < 1e-7 && tangent[0].y.abs() < 1e-9);
        assert!(intersect(11.0).is_empty());
        assert!(curve_plane_crossings(&k, &made.curve, &made.interval, &xy)
            .unwrap()
            .is_empty());
    }

    /// A curve lying in the plane lies in it over its whole interval, and over part of
    /// its range too: a line, a circle, an arc, a polyline (one range per segment, end to
    /// end) and a cubic spline, all in Z = 0. Moved 1 off the plane, each misses it.
    #[test]
    fn a_curve_lying_in_a_plane_is_in_it_over_its_whole_interval() {
        use crate::eval::Curve as Record;
        use std::f64::consts::{PI, TAU};

        let k = Kernel::default();
        let at = |z: f64| Frame {
            origin: [0.0, 0.0, z],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let spline = Record::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0],
            points: vec![
                [0.0, 0.0, 0.0],
                [1.0, 2.0, 0.0],
                [3.0, -1.0, 0.0],
                [4.0, 3.0, 0.0],
                [6.0, 0.0, 0.0],
            ],
        };
        let line = Record::Line {
            start: [0.0, 0.0, 0.0],
            end: [40.0, 3.0, 0.0],
        };
        let curves = [
            (line.clone(), [0.0, 1.0]),
            (line, [0.2, 0.7]),
            (
                Record::Circle {
                    frame: at(0.0),
                    radius: 10.0,
                },
                [0.0, TAU],
            ),
            (
                Record::Circle {
                    frame: at(0.0),
                    radius: 500.0,
                },
                [0.3, PI],
            ),
            (
                Record::Polyline {
                    points: vec![[0.0, 0.0, 0.0], [5.0, 1.0, 0.0], [7.0, 9.0, 0.0]],
                },
                [0.0, 2.0],
            ),
            (spline.clone(), [0.0, 1.0]),
            (spline, [0.1, 0.8]),
        ];
        for (record, range) in curves {
            let made = crate::curve::from_parameters::from_parameters(&k, &record, range).unwrap();
            let section = |z| curve_plane_section(&k, &made.curve, &made.interval, &at(z)).unwrap();
            assert_eq!(section(0.0), PlaneSection::InPlane, "{record:?} {range:?}");
            assert_eq!(
                section(1.0),
                PlaneSection::Meets {
                    points: Vec::new(),
                    in_plane: Vec::new(),
                },
                "{record:?} {range:?}"
            );
        }
    }

    /// Ranges cover an interval only end to end: a gap, a missing end, a range with a NaN
    /// end or no range at all leaves part of it uncovered.
    #[test]
    fn ranges_cover_an_interval_only_end_to_end() {
        let r = Extent1d::from_min_max;
        let whole = r(0.0, 2.0);
        assert!(covers(&[r(0.0, 2.0)], &whole));
        assert!(covers(&[r(0.0, 1.0), r(1.0, 2.0)], &whole));
        assert!(covers(&[r(0.0, 1.5), r(1.0, 2.0)], &whole));
        assert!(!covers(&[r(0.0, 1.0), r(1.1, 2.0)], &whole));
        assert!(!covers(&[r(0.1, 2.0)], &whole));
        assert!(!covers(&[r(0.0, 1.9)], &whole));
        assert!(!covers(&[], &whole));
        assert!(!covers(&[r(f64::NAN, 2.0)], &whole));
        assert!(!covers(&[r(0.0, f64::NAN)], &whole));
        assert!(!covers(&[r(0.0, 1.0), r(f64::NAN, 2.0)], &whole));
    }

    /// A cubic B-spline whose first four control points lie in Z = 0 lies in that
    /// plane over its first knot span (a span depends on four control points) and
    /// leaves it after (#19912). The solve gives that span as a range, without a point
    /// at its end. When the curve then crosses the plane, the crossing is a point and
    /// `curve_plane_crossings` keeps it: after the zeros the control heights 1, -2, -1
    /// change sign once, so the curve crosses once (variation diminishing).
    #[test]
    fn a_curve_partly_in_a_plane_gives_a_range_and_keeps_its_crossings() {
        let k = Kernel::default();
        let xy = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let placement = Axis2Placement::from_stored(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let plane = Surface::from(Plane::create_canonical(&placement).unwrap());
        let tol = zone_tol3d(&k, USE_DEFAULT);
        let solve = |c: &Curve| {
            let sols = plane
                .global_curve_intersect(
                    &k,
                    [BorrowedOperand::Curve(c), BorrowedOperand::Surface(&plane)],
                    &plane.natural_uv_domain_with_nurb(&k).unwrap(),
                    c,
                    &c.natural_interval(),
                    tol,
                )
                .unwrap();
            sols.as_slice()
                .iter()
                .map(|s| (s.solution_type, s.start.parameters[0], s.end.parameters[0]))
                .collect::<Vec<_>>()
        };
        let in_plane = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [3.0, 0.0, 0.0],
        ];
        let first_span = |c: &Curve| {
            (
                SolutionType::RangeOfValues,
                0.0,
                c.knots(&k, None).unwrap().0[1],
            )
        };

        let rises = curve(&[in_plane.as_slice(), &[[4.0, 0.0, 1.0], [5.0, 0.0, 2.0]]].concat());
        assert_eq!(solve(&rises), [first_span(&rises)]);
        assert!(
            curve_plane_crossings(&k, &rises, &rises.natural_interval(), &xy)
                .unwrap()
                .is_empty()
        );
        // The first span lies in the plane, not the whole curve.
        let (_, lo, hi) = first_span(&rises);
        assert_eq!(
            curve_plane_section(&k, &rises, &rises.natural_interval(), &xy).unwrap(),
            PlaneSection::Meets {
                points: Vec::new(),
                in_plane: vec![Extent1d::from_min_max(lo, hi)],
            }
        );

        // In the plane over its first and last spans, with a bump above it between: both
        // ends lie in the plane and there is no crossing, but the curve does not lie in it.
        let bump = curve(
            &[
                in_plane.as_slice(),
                &[[4.0, 0.0, 1.0]],
                &[
                    [5.0, 0.0, 0.0],
                    [6.0, 1.0, 0.0],
                    [7.0, 0.0, 0.0],
                    [8.0, 0.0, 0.0],
                ],
            ]
            .concat(),
        );
        let knots = bump.knots(&k, None).unwrap().0;
        let (first, last) = (knots[1], knots[knots.len() - 2]);
        assert_eq!(
            curve_plane_section(&k, &bump, &bump.natural_interval(), &xy).unwrap(),
            PlaneSection::Meets {
                points: Vec::new(),
                in_plane: vec![
                    Extent1d::from_min_max(0.0, first),
                    Extent1d::from_min_max(last, 1.0),
                ],
            }
        );

        let wave = curve(
            &[
                in_plane.as_slice(),
                &[[4.0, 0.0, 1.0], [5.0, 0.0, -2.0], [6.0, 0.0, -1.0]],
            ]
            .concat(),
        );
        let sols = solve(&wave);
        let [range, (kind, t, _)] = sols[..] else {
            panic!("{sols:?}")
        };
        assert_eq!(range, first_span(&wave));
        assert_eq!(kind, SolutionType::SingleValue);
        let crossing = wave.evaluate_point(&k, t).unwrap();
        assert!(t > range.2 && crossing.z.abs() <= tol, "{t} {crossing:?}");
        let hits = curve_plane_crossings(&k, &wave, &wave.natural_interval(), &xy).unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(
            hits[0].distance(Point2::new(crossing.x, crossing.y)) <= tol,
            "{hits:?}"
        );

        // Heights 1, 1, -1 after the zeros cross once, and the curve ends on the
        // plane coming up from below, at its start: where the range starts, but at
        // the other end of the curve, so that end is a point of its own.
        let returns = curve(
            &[
                in_plane.as_slice(),
                &[
                    [4.0, 0.0, 1.0],
                    [2.0, -3.0, 1.0],
                    [1.0, -1.0, -1.0],
                    [0.0, 0.0, 0.0],
                ],
            ]
            .concat(),
        );
        let sols = solve(&returns);
        let [range, (kind, t, _), (end_kind, end, _)] = sols[..] else {
            panic!("{sols:?}")
        };
        assert_eq!(range, first_span(&returns));
        assert_eq!(
            (kind, end_kind),
            (SolutionType::SingleValue, SolutionType::SingleValue)
        );
        let crossing = returns.evaluate_point(&k, t).unwrap();
        assert!(t > range.2 && crossing.z.abs() <= tol, "{t} {crossing:?}");
        assert_eq!(end, 1.0);
        let hits = curve_plane_crossings(&k, &returns, &returns.natural_interval(), &xy).unwrap();
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(
            hits.iter()
                .any(|h| h.distance(Point2::new(0.0, 0.0)) <= tol),
            "{hits:?}"
        );
    }

    fn curve(points: &[[f64; 3]]) -> Curve {
        let points: Vec<Point3> = points
            .iter()
            .map(|p| Point3::new(p[0], p[1], p[2]))
            .collect();
        Curve::from(crate::primitive::api_curves::create_curve(&points).unwrap())
    }

    /// Two segments of one line that overlap from x = 4 to x = 10 meet in one stretch, by both
    /// its ends, and in no point (the points at the stretch's ends are the stretch's); two
    /// segments that cross at (5, 0, 0) meet in that one point and no stretch.
    #[test]
    fn curve_contacts_tell_points_from_stretches() {
        let k = Kernel::default();
        let a = curve(&[[0., 0., 0.], [3., 0., 0.], [7., 0., 0.], [10., 0., 0.]]);
        let b = curve(&[[4., 0., 0.], [7., 0., 0.], [11., 0., 0.], [14., 0., 0.]]);
        let (ia, ib) = (a.natural_interval(), b.natural_interval());
        let met = curve_contacts(&k, &a, &ia, &b, &ib, 1e-6).unwrap();
        assert!(met.points.is_empty(), "{met:?}");
        assert_eq!(met.stretches.len(), 1, "{met:?}");
        let [(s1, _), (e1, _)] = met.stretches[0];
        let (s, e) = (
            a.evaluate_point(&k, s1).unwrap(),
            a.evaluate_point(&k, e1).unwrap(),
        );
        let mut xs = [s.x, e.x];
        xs.sort_by(f64::total_cmp);
        assert!(
            (xs[0] - 4.0).abs() < 1e-6 && (xs[1] - 10.0).abs() < 1e-6,
            "{xs:?}"
        );

        let c = curve(&[[5., -5., 0.], [5., -2., 0.], [5., 2., 0.], [5., 5., 0.]]);
        let ic = c.natural_interval();
        let met = curve_contacts(&k, &a, &ia, &c, &ic, 1e-6).unwrap();
        assert!(met.stretches.is_empty(), "{met:?}");
        assert_eq!(met.points.len(), 1, "{met:?}");
        let p = a.evaluate_point(&k, met.points[0].0).unwrap();
        assert!(p.distance(Point3::new(5., 0., 0.)) < 1e-6, "{p:?}");
    }

    /// Two curves in planes 4 apart meet nowhere in space; seen along the planes' normal they
    /// cross, at parameters whose points lie one above the other, 4 apart. A zero tolerance
    /// or direction is refused.
    #[test]
    fn curve_crossings_are_found_in_space_or_as_seen_along_a_direction() {
        let k = Kernel::default();
        let a = curve(&[[0., 0., 0.], [10., -3., 0.], [20., 3., 0.], [30., -6., 0.]]);
        let b = curve(&[[10., -5., 4.], [15., -3., 4.], [10., 3., 4.], [20., 6., 4.]]);
        let (ia, ib) = (a.natural_interval(), b.natural_interval());
        assert!(curve_crossings(&k, &a, &ia, &b, &ib, None, 1e-6)
            .unwrap()
            .is_empty());
        let seen =
            curve_crossings(&k, &a, &ia, &b, &ib, Some(Vec3::new(0., 0., 1.)), 1e-6).unwrap();
        assert!(!seen.is_empty());
        for (t1, t2) in seen {
            let (p, q) = (
                a.evaluate_point(&k, t1).unwrap(),
                b.evaluate_point(&k, t2).unwrap(),
            );
            assert!(
                (p.x - q.x).abs() < 1e-6 && (p.y - q.y).abs() < 1e-6,
                "{p:?} {q:?}"
            );
            assert!((q.z - p.z - 4.0).abs() < 1e-9, "{p:?} {q:?}");
        }
        assert!(curve_crossings(&k, &a, &ia, &b, &ib, None, 0.0).is_err());
        assert!(curve_crossings(&k, &a, &ia, &b, &ib, Some(Vec3::ZERO), 1e-6).is_err());
    }

    #[test]
    fn intersect_curves_reports_the_crossings_and_no_crossing_is_an_error() {
        // SM_API_test TestSmIntersectCurves
        let k = Kernel::default();
        let a = curve(&[[0., 0., 0.], [10., -3., 0.], [20., 3., 0.], [30., -6., 0.]]);
        let b = curve(&[[10., -5., 0.], [15., -3., 0.], [10., 3., 0.], [20., 6., 0.]]);
        let r = intersect_curves(&k, &a, &b, true).unwrap();
        assert!(!r.params1.is_empty());
        assert_eq!(r.params1.len(), r.params2.len());
        let points = r.points.unwrap();
        assert_eq!(points.len(), r.params1.len());
        for (p, t) in points.iter().zip(&r.params1) {
            assert_eq!(*p, a.evaluate_point(&k, *t).unwrap());
        }
        let far = curve(&[
            [0., 50., 0.],
            [10., 51., 0.],
            [20., 52., 0.],
            [30., 53., 0.],
        ]);
        let e = intersect_curves(&k, &a, &far, false).unwrap_err();
        assert_eq!(
            e,
            SolidError::intersect(OP_CURVES, IntersectFailure::NoIntersection)
        );
    }

    #[test]
    fn intersect_breps_of_overlapping_boxes_gives_curves() {
        // SM_API_test TestSmIntersectBreps (with a second box for speed)
        let mut k = Kernel::default();
        let mut a =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 5.0, 10.0, 15.0)
                .unwrap();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(3.0, 5.0, 2.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let (r, status) = intersect_breps(&k, BrepOperands::Two(&mut a, &mut b), true);
        status.unwrap();
        assert!(!r.curves.is_empty());
        assert!(r.points.is_some());
    }

    #[test]
    fn curve_through_a_box_meets_two_faces_and_misses_far_away() {
        // SM_API_test TestSmIntersectCurveBrep / CurveFace / CurveSurface
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let line = Curve::from(
            crate::primitive::api_curves::create_line_segment(
                Point3::new(3.0, 4.0, -5.0),
                Point3::new(3.0, 4.0, 15.0),
            )
            .unwrap(),
        );
        let hits = intersect_curve_brep(&k, &line, &mut b).unwrap();
        assert!(hits.curves.is_empty());
        assert_eq!(hits.points.len(), 2, "{:?}", hits.points);
        for p in &hits.points {
            assert!((p.x - 3.0).abs() < 1e-9 && (p.y - 4.0).abs() < 1e-9);
        }

        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        let on_faces: usize = faces
            .iter()
            .map(|&f| intersect_curve_face(&k, &line, &mut b, f).map_or(0, |h| h.points.len()))
            .sum();
        assert_eq!(on_faces, 2);

        let far = Curve::from(
            crate::primitive::api_curves::create_line_segment(
                Point3::new(30.0, 40.0, -5.0),
                Point3::new(30.0, 40.0, 15.0),
            )
            .unwrap(),
        );
        let e = intersect_curve_brep(&k, &far, &mut b).unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoIntersection),
            "{e:?}"
        );
        assert_eq!(e.sm_status(), Some(SM_ERR), "{e:?}");
    }

    #[test]
    fn intersect_surfaces_returns_the_curves_with_the_status() {
        let k = Kernel::default();
        let frame = |z: f64| {
            let mut f = Axis2Placement::default();
            f.set_canonical(Point3::new(0.0, 0.0, z), Vec3::X, Vec3::Y)
                .unwrap();
            f
        };
        let sphere = Surface::from(
            crate::surface::sphere::Sphere::create_canonical(&k, &frame(0.0), 2.0).unwrap(),
        );
        let plane = |z: f64| Surface::from(Plane::create_canonical(&frame(z)).unwrap());
        let (curves, status) = intersect_surfaces(&k, &sphere, &plane(1.0));
        status.unwrap();
        assert!(!curves.is_empty());
        let (curves, status) = intersect_surfaces(&k, &sphere, &plane(5.0));
        assert!(
            matches!(&status, Err(e) if *e == SolidError::intersect(OP_SURFACES, IntersectFailure::NoIntersection)),
            "{status:?}"
        );
        assert!(curves.is_empty());
    }

    #[test]
    fn zero_normal_is_invalid_input_and_length_does_not_matter() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 5.0, 10.0, 15.0)
                .unwrap();
        let at = Point3::new(0.0, 0.0, 7.0);
        let r = intersect_brep_with_plane(&k, &mut b, at, Vec3::ZERO);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        let unit = intersect_brep_with_plane(&k, &mut b, at, Vec3::Z).unwrap();
        let long = intersect_brep_with_plane(&k, &mut b, at, Vec3::new(0.0, 0.0, 5.0)).unwrap();
        assert_eq!(unit.len(), 4);
        assert_eq!(long.len(), unit.len());
    }

    /// tangency-labs/solidcraft#17720: `refuse_points_where_a_plane_crosses` is a
    /// post-condition on the result, whatever tolerance found it. The plane `z = 0` over its
    /// natural domain crosses the unit sphere about `(0, 0, 0.3)` (its points reach `z =
    /// 1.3` and `z = -0.7`). A result of one touching point, deviation 0.2, is refused in
    /// either order, naming the default tolerance (the same in either order); within the
    /// default, within a caller's larger tolerance, or with the sphere wholly above the
    /// plane, it is kept. (Since the default no longer runs at the plane's size, no
    /// plane-first case of the goldens reaches the refusal: a loop on the barrel of
    /// `ssi-revolution-plane-near-profile-extremum` is found down to about 4 tolerances
    /// across and missed below, never traced as a lone touching point.)
    #[test]
    fn touching_points_where_a_plane_crosses_are_refused() {
        use crate::error::ErrorKind;
        let k = Kernel::default();
        let frame = |o: Point3| {
            let mut f = Axis2Placement::default();
            f.set_canonical(o, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0))
                .unwrap();
            f
        };
        let plane = Surface::from(Plane::create_canonical(&frame(Point3::ZERO)).unwrap());
        let sphere_at = |z: f64| {
            Surface::from(
                crate::surface::sphere::Sphere::create_canonical(
                    &k,
                    &frame(Point3::new(0.0, 0.0, z)),
                    1.0,
                )
                .unwrap(),
            )
        };
        let touching = |deviation: f64| SurfaceIntersection {
            curve_types: vec![TsectCurveType::Touching],
            deviations: vec![deviation],
            ..SurfaceIntersection::default()
        };
        let refuse = |a: &Surface, b: &Surface, tol: Option<f64>, r: &SurfaceIntersection| {
            let da = a.natural_uv_domain_with_nurb(&k).unwrap();
            let db = b.natural_uv_domain_with_nurb(&k).unwrap();
            refuse_points_where_a_plane_crosses(&k, [a, b], [&da, &db], tol, r)
        };
        let sphere = sphere_at(0.3);
        let dp = plane.natural_uv_domain_with_nurb(&k).unwrap();
        let ds = sphere.natural_uv_domain_with_nurb(&k).unwrap();
        let tolerance = SurfaceIntersector::new(&k, &plane, &dp, &sphere, &ds, false)
            .unwrap()
            .this_approx_tol_3d;
        assert!(tolerance < 0.01, "{tolerance}");
        for (a, b) in [(&plane, &sphere), (&sphere, &plane)] {
            let e = refuse(a, b, None, &touching(0.2)).unwrap_err();
            assert_eq!(
                e.intersect_failure(),
                Some(&IntersectFailure::PointsWhereAPlaneCrosses {
                    tolerance,
                    surface_tolerance: tolerance
                }),
                "{e}"
            );
            assert_eq!(e.kind(), ErrorKind::NotWithinTolerance);
            refuse(a, b, None, &touching(0.5 * tolerance)).unwrap();
            refuse(a, b, Some(0.5), &touching(0.2)).unwrap();
        }
        refuse(&plane, &sphere_at(5.0), None, &touching(0.2)).unwrap();
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
