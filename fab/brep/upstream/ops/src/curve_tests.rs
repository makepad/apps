
    use super::*;

    #[test]
    fn iges_closed_direction_ignores_knot_spacing() {
        let points = vec![
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
            [1., 0., 0.],
        ];
        let a = Curve::Spline {
            knots: vec![0., 0., 0.7, 0.8, 0.9, 1., 1.],
            points: points.clone(),
        };
        let b = Curve::Spline {
            knots: vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
            points: points.clone(),
        };
        assert!(closed_runs_forward(&a, [0., 1.], &b, [0., 1.]).unwrap());
        let mut reversed = points;
        reversed.reverse();
        let c = Curve::Spline {
            knots: vec![0., 0., 0.25, 0.5, 0.75, 1., 1.],
            points: reversed,
        };
        assert!(!closed_runs_forward(&a, [0., 1.], &c, [0., 1.]).unwrap());
    }

    #[test]
    fn iges_edge_samples_use_vertices_inside_longer_curves() {
        let a = Curve::Line {
            start: [-1., 0., 0.],
            end: [11., 0., 0.],
        };
        let ends = [[0., 0., 0.], [10., 0., 0.]];
        let samples = edge_vertex_samples(&a, [0., 1.], ends, 1e-6, &[0., 0.5, 1.]).unwrap();
        // The bounded line is x=10t, hence its midpoint is x=5.
        for (sample, want) in samples.iter().zip([ends[0], [5., 0., 0.], ends[1]]) {
            for (got, expected) in sample.point.iter().zip(want) {
                assert!((got - expected).abs() < 1e-6);
            }
        }
    }

    /// An ellipse in the XY plane, found from its centre, the end of its major axis and the
    /// plane's normal, is as long as the record ellipse with that frame; equal radii make a
    /// circle, and a major end on the centre or a normal of no length are refused.
    #[test]
    fn an_ellipse_in_a_plane_is_as_long_as_its_record_ellipse() {
        let (center, normal) = ([1.0, 2.0, 3.0], [0.0, 0.0, 1.0]);
        let len = ellipse_length_in_plane(center, [1.0, 9.0, 3.0], normal, 3.0).unwrap();
        let record = Curve::Ellipse {
            frame: solidcore_record::brep::Frame {
                origin: center,
                x_axis: [0.0, 1.0, 0.0],
                y_axis: [-1.0, 0.0, 0.0],
            },
            radii: [7.0, 3.0],
        };
        let want = arc_length(&record, Some([0.0, std::f64::consts::TAU])).unwrap();
        assert_eq!(len, want);
        let circle = ellipse_length_in_plane(center, [6.0, 2.0, 3.0], normal, 5.0).unwrap();
        assert!(
            (circle - 10.0 * std::f64::consts::PI).abs() < 1e-9,
            "{circle}"
        );
        assert_eq!(
            ellipse_length_in_plane(center, center, normal, 3.0),
            Err(Error::Argument)
        );
        assert_eq!(
            ellipse_length_in_plane(center, [6.0, 2.0, 3.0], [0.0; 3], 3.0),
            Err(Error::Argument)
        );
    }

    /// A line and an arc lying in Z = 0 lie in it over their whole record intervals (the
    /// arc's in radians). The same line tilted out of the plane crosses it once, at its
    /// start, and an arc in a parallel plane misses it.
    #[test]
    fn plane_section_tells_a_curve_in_the_plane_from_one_that_crosses_it() {
        use solidcore_record::{Plane, Vec2};

        let flat = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [40.0, 3.0, 0.0],
        };
        assert_eq!(
            plane_section(&flat, [0.0, 1.0], &Plane::XY),
            Ok(PlaneSection::InPlane)
        );
        let tilted = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [40.0, 3.0, 1.0],
        };
        assert_eq!(
            plane_section(&tilted, [0.0, 1.0], &Plane::XY),
            Ok(PlaneSection::Meets {
                points: vec![Vec2::new(0.0, 0.0)],
                in_plane: Vec::new(),
            })
        );
        let arc = |z| Curve::Circle {
            frame: solidcore_record::brep::Frame {
                origin: [5.0, 0.0, z],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 10.0,
        };
        assert_eq!(
            plane_section(&arc(0.0), [0.3, std::f64::consts::PI], &Plane::XY),
            Ok(PlaneSection::InPlane)
        );
        assert_eq!(
            plane_section(&arc(1.0), [0.3, std::f64::consts::PI], &Plane::XY),
            Ok(PlaneSection::Meets {
                points: Vec::new(),
                in_plane: Vec::new(),
            })
        );
    }

    /// A curve lying in Z = 0 over part of its length gives that part, with its record
    /// interval and end points, and no point at the part's ends. A polyline in the plane
    /// over its first segment, then rising, gives that segment, parameter 0 to 1. A cubic
    /// spline in the plane over its first and last spans, with a bump above it between,
    /// gives both spans: its first four and last four control points lie in the plane, and
    /// a cubic span depends on four.
    #[test]
    fn plane_section_gives_the_parts_of_a_curve_lying_in_the_plane() {
        use solidcore_record::{Plane, Vec3};

        let rises = Curve::Polyline {
            points: vec![
                [0.0, 0.0, 0.0],
                [5.0, 0.0, 0.0],
                [5.0, 0.0, 3.0],
                [9.0, 0.0, 3.0],
            ],
        };
        assert_eq!(
            plane_section(&rises, [0.0, 3.0], &Plane::XY),
            Ok(PlaneSection::Meets {
                points: Vec::new(),
                in_plane: vec![PlanePart {
                    interval: [0.0, 1.0],
                    ends: [Vec3::new(0.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0)],
                }],
            })
        );

        let bump = Curve::Spline {
            knots: vec![
                0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 6.0, 6.0, 6.0,
            ],
            points: vec![
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [20.0, 0.0, 0.0],
                [30.0, 0.0, 0.0],
                [40.0, 0.0, 20.0],
                [50.0, 0.0, 0.0],
                [60.0, 0.0, 0.0],
                [70.0, 0.0, 0.0],
                [80.0, 0.0, 0.0],
            ],
        };
        let Ok(PlaneSection::Meets { points, in_plane }) =
            plane_section(&bump, [0.0, 6.0], &Plane::XY)
        else {
            panic!("the bump spline does not lie in the plane everywhere");
        };
        assert!(points.is_empty(), "{points:?}");
        let near = |a: Vec3, b: [f64; 3]| {
            <[f64; 3]>::from(a)
                .iter()
                .zip(b)
                .all(|(x, y)| (x - y).abs() < 1e-9)
        };
        let [first, last] = in_plane[..] else {
            panic!("{in_plane:?}")
        };
        assert_eq!(first.interval, [0.0, 1.0]);
        assert_eq!(last.interval, [5.0, 6.0]);
        assert!(near(first.ends[0], [0.0, 0.0, 0.0]), "{first:?}");
        assert!(near(last.ends[1], [80.0, 0.0, 0.0]), "{last:?}");
        assert!(first.ends[1].z.abs() < 1e-12 && last.ends[0].z.abs() < 1e-12);
    }

    #[test]
    fn piece_plane_crossings_keep_shared_endpoints_once() {
        use solidcore_record::Plane;

        let a = Curve::Line {
            start: [-1.0, -1.0, 0.0],
            end: [0.0, 0.0, 0.0],
        };
        let b = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [1.0, 1.0, 0.0],
        };
        let c = Curve::Line {
            start: [2.0, -1.0, 0.0],
            end: [2.0, 1.0, 0.0],
        };
        let hits = piece_plane_crossings(
            &[(&a, [0.0, 1.0]), (&b, [0.0, 1.0]), (&c, [0.0, 1.0])],
            &Plane::XZ,
        )
        .unwrap();
        assert_eq!(hits.len(), 2);
        assert!(hits[0].x.abs() < 1e-7 && hits[0].y.abs() < 1e-7);
        assert!((hits[1].x - 2.0).abs() < 1e-7 && hits[1].y.abs() < 1e-7);
        assert!(piece_plane_crossings(&[], &Plane::XZ).unwrap().is_empty());
    }

    #[test]
    fn piece_plane_crossings_follow_the_kernel_zone_boundary() {
        use solidcore_record::Plane;

        let tolerance = run("test::plane_crossing_tolerance", |k| {
            Ok(solidcore::geom::tol::zone_tol3d(
                k,
                solidcore::geom::tol::USE_DEFAULT,
            ))
        })
        .unwrap();
        let a = Curve::Line {
            start: [-1.0, -1.0, 0.0],
            end: [0.0, 0.0, 0.0],
        };
        let b = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [1.0, 1.0, 0.0],
        };
        // The first two pieces share an endpoint. The third crosses at a
        // known distance below, on, or above the kernel's coincidence boundary.
        for (factor, expected) in [(0.5, 1), (1.0, 1), (1.5, 2)] {
            let offset = factor * tolerance;
            let c = Curve::Line {
                start: [offset, -1.0, 0.0],
                end: [offset, 1.0, 0.0],
            };
            let hits = piece_plane_crossings(
                &[(&a, [0.0, 1.0]), (&b, [0.0, 1.0]), (&c, [0.0, 1.0])],
                &Plane::XZ,
            )
            .unwrap();
            assert_eq!(
                hits.len(),
                expected,
                "distance = {factor} times zone tolerance"
            );
            assert_eq!(hits[0], solidcore_record::Vec2::ZERO);
            if expected == 2 {
                assert_eq!(hits[1], solidcore_record::Vec2::new(offset, 0.0));
            }
        }
    }

    #[test]
    fn plane_crossings_keep_line_endpoints_and_refuse_hostile_inputs() {
        use solidcore_record::{Plane, Vec2, Vec3};

        for (start, end, expected) in [
            ([-1.0, -2.0, 0.0], [1.0, 0.0, 0.0], 1.0),
            ([-1.0, 0.0, 0.0], [1.0, -2.0, 0.0], -1.0),
            ([-1.0, -2.0, 0.0], [1.0, 2.0, 0.0], 0.0),
        ] {
            assert_eq!(
                plane_crossings(&Curve::Line { start, end }, [0.0, 1.0], &Plane::XZ),
                Ok(vec![Vec2::new(expected, 0.0)])
            );
        }
        let line = Curve::Line {
            start: [-1.0, -2.0, 0.0],
            end: [1.0, 2.0, 0.0],
        };
        for interval in [[0.0, f64::NAN], [0.0, f64::INFINITY], [1.0, 0.0]] {
            assert_eq!(
                plane_crossings(&line, interval, &Plane::XZ),
                Err(Error::Argument)
            );
        }
        for plane in [
            Plane {
                origin: Vec3::new(f64::NAN, 0.0, 0.0),
                ..Plane::XZ
            },
            Plane {
                x: Vec3::ZERO,
                ..Plane::XZ
            },
            Plane {
                y: Vec3::X,
                ..Plane::XZ
            },
            Plane {
                x: Vec3::new(f64::INFINITY, 0.0, 0.0),
                ..Plane::XZ
            },
        ] {
            assert_eq!(
                plane_crossings(&line, [0.0, 1.0], &plane),
                Err(Error::Argument)
            );
        }
        let invalid = Curve::Line {
            start: [f64::NAN, 0.0, 0.0],
            end: [1.0, 2.0, 0.0],
        };
        assert_eq!(
            plane_crossings(&invalid, [0.0, 1.0], &Plane::XZ),
            Err(Error::Argument)
        );
    }

    const SQUARE: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ];

    #[test]
    fn a_cubic_is_its_chord_only_within_the_zone_tolerance() {
        // Chord 10 along x; the zone tolerance is 1e-5.
        let off = |y: f64| [[0., 0., 0.], [3., y, 0.], [7., 0., 0.], [10., 0., 0.]];
        let class = |p| classify_cubic(p).unwrap();
        assert_eq!(class(off(0.)), CubicStanding::Chord);
        assert_eq!(class(off(0.9e-5)), CubicStanding::Chord);
        assert_eq!(class(off(1.1e-5)), CubicStanding::Curve);
        assert_eq!(class(off(2.)), CubicStanding::Curve);
        // A point is its own chord.
        assert_eq!(class([[1., 2., 3.]; 4]), CubicStanding::Chord);
        // Inner control points almost on the start, 0.002 off a chord of 100: the speed
        // there falls below the check's tolerance (#16190).
        assert_eq!(
            class([
                [0., 0., 0.],
                [0.001, 0.002, 0.],
                [0.002, 0.001, 0.],
                [0., 100., 0.]
            ]),
            CubicStanding::Refused
        );
        assert!(classify_cubic([[f64::NAN, 0., 0.]; 4]).is_err());
        assert!(classify_cubic([[f64::INFINITY, 0., 0.]; 4]).is_err());
    }

    #[test]
    fn a_cubic_through_four_points_is_clamped_on_its_end_points() {
        let c = cv_curve(&SQUARE, 3).unwrap();
        let Curve::Spline { knots, points } = &c else {
            panic!("a spline")
        };
        assert_eq!(knots, &vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(points, &SQUARE.to_vec());
        // Clamped: the curve starts and ends on its first and last points (the comb's end teeth
        // stand on the curve's ends).
        let ends = curve_comb(&c, [0.0, 1.0], 2).unwrap();
        assert_eq!(ends.len(), 2);
        for (tooth, cv) in ends.iter().zip([SQUARE[0], SQUARE[3]]) {
            assert!(
                tooth.at.iter().zip(cv).all(|(a, b)| (a - b).abs() < 1e-12),
                "{:?}",
                tooth.at
            );
        }
        // Fewer points lower the degree: two points make a line, three a quadratic.
        let Curve::Spline { knots, .. } = cv_curve(&SQUARE[..2], 3).unwrap() else {
            panic!()
        };
        assert_eq!(knots, vec![0.0, 0.0, 1.0, 1.0]);
        let Curve::Spline { knots, .. } = cv_curve(&SQUARE[..3], 5).unwrap() else {
            panic!()
        };
        assert_eq!(knots, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn bad_control_points_are_refused() {
        assert_eq!(cv_curve(&SQUARE[..1], 3), Err(Error::Argument));
        assert_eq!(
            cv_curve(&[[0.0; 3], [f64::NAN, 0.0, 0.0]], 1),
            Err(Error::Argument)
        );
        assert_eq!(cv_curve(&SQUARE, 0), Err(Error::Argument));
        assert_eq!(cv_curve(&SQUARE, MAX_DEGREE + 1), Err(Error::Argument));
    }

    #[test]
    fn moving_a_cv_changes_only_that_point() {
        let c = cv_curve(&SQUARE, 3).unwrap();
        let moved = move_cv(&c, 2, [12.0, 14.0, 3.0]).unwrap();
        let (
            Curve::Spline {
                knots: k0,
                points: p0,
            },
            Curve::Spline {
                knots: k1,
                points: p1,
            },
        ) = (&c, &moved)
        else {
            panic!()
        };
        assert_eq!(k0, k1);
        assert_eq!(p1[2], [12.0, 14.0, 3.0]);
        for i in [0, 1, 3] {
            assert_eq!(p0[i], p1[i]);
        }
        assert_eq!(move_cv(&c, 4, [0.0; 3]), Err(Error::Argument));
        assert_eq!(
            move_cv(&c, 1, [f64::INFINITY, 0.0, 0.0]),
            Err(Error::Argument)
        );
        assert_eq!(
            move_cv(
                &Curve::Line {
                    start: [0.0; 3],
                    end: [1.0; 3]
                },
                0,
                [0.0; 3]
            ),
            Err(Error::Argument)
        );
    }

    #[test]
    fn moving_a_repeated_cv_of_a_closed_curve_moves_its_copy() {
        let c = crate::curve_fit::closed_cv_curve(&SQUARE, 3).unwrap();
        // points 0, 1 and 2 are repeated as 4, 5 and 6
        for (index, copy) in [(1, 5), (5, 1), (0, 4), (6, 2)] {
            let moved = move_cv(&c, index, [5.0, -3.0, 2.0]).unwrap();
            let Curve::Spline { points, knots } = &moved else {
                panic!()
            };
            assert_eq!(points[index], [5.0, -3.0, 2.0]);
            assert_eq!(points[copy], [5.0, -3.0, 2.0]);
            let Curve::Spline { knots: k0, .. } = &c else {
                panic!()
            };
            assert_eq!(knots, k0);
        }
        // the one point not repeated moves alone
        let moved = move_cv(&c, 3, [5.0, -3.0, 2.0]).unwrap();
        let (Curve::Spline { points: p0, .. }, Curve::Spline { points: p1, .. }) = (&c, &moved)
        else {
            panic!()
        };
        for i in [0, 1, 2, 4, 5, 6] {
            assert_eq!(p0[i], p1[i]);
        }
        // repeated points on unclamped knots that are not periodic move alone
        let (a, b, c) = ([0.0; 3], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]);
        let open = Curve::Spline {
            knots: vec![-2.0, -1.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0],
            points: vec![a, b, c, a, b],
        };
        let moved = move_cv(&open, 0, [1.0, 1.0, 1.0]).unwrap();
        let Curve::Spline { points, .. } = &moved else {
            panic!()
        };
        assert_eq!((points[0], points[3]), ([1.0, 1.0, 1.0], a));
        // a clamped curve whose last point is its first is not periodic
        let mut ring = SQUARE.to_vec();
        ring.push(SQUARE[0]);
        let open = cv_curve(&ring, 3).unwrap();
        let moved = move_cv(&open, 0, [1.0, 1.0, 1.0]).unwrap();
        let Curve::Spline { points, .. } = &moved else {
            panic!()
        };
        assert_eq!(points[4], SQUARE[0]);
    }

    /// The matrix of the reflection about the plane y = 0.
    const MIRROR_Y: [[f64; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    #[test]
    fn a_record_line_and_polyline_follow_an_affine_map() {
        // x' = 2x + y + 10, y' = -y + 20, z' = z + 30.
        let map = [
            [2.0, 0.0, 0.0, 0.0],
            [1.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 30.0, 1.0],
        ];
        let line = Curve::Line {
            start: [1.0, 2.0, 3.0],
            end: [4.0, 5.0, 6.0],
        };
        assert_eq!(
            transform(&line, &map).unwrap(),
            Curve::Line {
                start: [14.0, 18.0, 33.0],
                end: [23.0, 15.0, 36.0],
            }
        );
        let polyline = Curve::Polyline {
            points: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [-1.0, 0.0, 2.0]],
        };
        assert_eq!(
            transform(&polyline, &map).unwrap(),
            Curve::Polyline {
                points: vec![[14.0, 18.0, 33.0], [23.0, 15.0, 36.0], [8.0, 20.0, 32.0]],
            }
        );
    }

    fn assert_quadratic_conic(image: Curve, poles: [[f64; 3]; 9]) {
        let Curve::RationalSpline { knots, homogeneous } = image else {
            panic!("an exact rational quadratic: {image:?}")
        };
        assert_eq!(
            knots,
            vec![0.0, 0.0, 0.0, 90.0, 90.0, 180.0, 180.0, 270.0, 270.0, 360.0, 360.0, 360.0]
        );
        assert_eq!(homogeneous.len(), poles.len());
        for (i, (actual, expected)) in homogeneous.iter().zip(poles).enumerate() {
            let weight = if i % 2 == 0 {
                1.0
            } else {
                std::f64::consts::FRAC_1_SQRT_2
            };
            assert!((actual[3] - weight).abs() < 1e-14);
            for (got, point) in actual.iter().zip(expected) {
                assert!(
                    (got - point * weight).abs() < 1e-12,
                    "pole {i}: {actual:?}, {expected:?}"
                );
            }
        }
    }

    #[test]
    fn a_record_circle_translates_as_an_exact_rational_quadratic() {
        let circle = Curve::Circle {
            frame: solidcore_record::brep::Frame {
                origin: [500.0, 100.0, 250.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 150.0,
        };
        let up = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 100.0, 1.0],
        ];
        assert_quadratic_conic(
            transform(&circle, &up).unwrap(),
            [
                [650.0, 100.0, 350.0],
                [650.0, 100.0, 500.0],
                [500.0, 100.0, 500.0],
                [350.0, 100.0, 500.0],
                [350.0, 100.0, 350.0],
                [350.0, 100.0, 200.0],
                [500.0, 100.0, 200.0],
                [650.0, 100.0, 200.0],
                [650.0, 100.0, 350.0],
            ],
        );
    }

    #[test]
    fn a_record_ellipse_keeps_its_exact_conic_under_shear_scale_and_reflection() {
        let ellipse = Curve::Ellipse {
            frame: solidcore_record::brep::Frame {
                origin: [2.0, 3.0, 4.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radii: [3.0, 2.0],
        };
        let map = [
            [2.0, 0.0, 0.0, 0.0],
            [1.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 30.0, 1.0],
        ];
        assert_quadratic_conic(
            transform(&ellipse, &map).unwrap(),
            [
                [23.0, 17.0, 34.0],
                [25.0, 15.0, 34.0],
                [19.0, 15.0, 34.0],
                [13.0, 15.0, 34.0],
                [11.0, 17.0, 34.0],
                [9.0, 19.0, 34.0],
                [15.0, 19.0, 34.0],
                [21.0, 19.0, 34.0],
                [23.0, 17.0, 34.0],
            ],
        );
    }

    #[test]
    fn a_cubic_reflected_about_y_0_has_its_cvs_mirrored_exactly() {
        let wave = [
            [0.0, 1.0, 0.5],
            [2.0, 3.0, -1.0],
            [4.0, -2.0, 0.25],
            [6.0, 0.5, 2.0],
            [8.0, 4.0, 0.0],
        ];
        let c = cv_curve(&wave, 3).unwrap();
        let image = transform(&c, &MIRROR_Y).unwrap();
        let (
            Curve::Spline { knots, points },
            Curve::Spline {
                knots: k1,
                points: p1,
            },
        ) = (&c, &image)
        else {
            panic!("a spline: {image:?}")
        };
        assert_eq!(k1, knots);
        let mirrored: Vec<[f64; 3]> = points.iter().map(|&[x, y, z]| [x, -y, z]).collect();
        assert_eq!(p1, &mirrored);
        // Twice is the curve again.
        assert_eq!(transform(&image, &MIRROR_Y).unwrap(), c);
    }

    #[test]
    fn a_rational_curve_keeps_its_weights_and_knots() {
        // A quarter circle of radius 10 about the origin, as a rational quadratic.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        let image = transform(&arc, &MIRROR_Y).unwrap();
        let (
            Curve::RationalSpline { knots, homogeneous },
            Curve::RationalSpline {
                knots: k1,
                homogeneous: h1,
            },
        ) = (&arc, &image)
        else {
            panic!("a rational spline: {image:?}")
        };
        assert_eq!(k1, knots);
        for (p, q) in homogeneous.iter().zip(h1) {
            assert_eq!(q[3], p[3], "the weight");
            let mirrored = [p[0], -p[1], p[2]];
            assert!(
                q.iter().zip(mirrored).all(|(a, b)| (a - b).abs() < 1e-12),
                "{q:?} against {mirrored:?}"
            );
        }
    }

    #[test]
    fn a_motion_takes_rows_as_the_axes_images_and_row_3_as_the_move() {
        // A quarter turn about z (x to y, y to -x), then a move by (1, 2, 3): the convention of
        // `Body::transform`.
        let turn = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 2.0, 3.0, 1.0],
        ];
        let image = transform(&cv_curve(&SQUARE, 3).unwrap(), &turn).unwrap();
        let Curve::Spline { points, .. } = &image else {
            panic!("a spline: {image:?}")
        };
        let moved: Vec<[f64; 3]> = SQUARE
            .iter()
            .map(|&[x, y, z]| [1.0 - y, 2.0 + x, 3.0 + z])
            .collect();
        assert_eq!(points, &moved);
    }

    #[test]
    fn a_closed_curve_stays_closed() {
        let c = crate::curve_fit::closed_cv_curve(&SQUARE, 3).unwrap();
        let image = transform(&c, &MIRROR_Y).unwrap();
        let (Curve::Spline { knots, .. }, Curve::Spline { knots: k1, points }) = (&c, &image)
        else {
            panic!("a spline: {image:?}")
        };
        assert_eq!(k1, knots);
        // points 0, 1 and 2 are repeated as 4, 5 and 6
        for (p, copy) in points.iter().zip(&points[4..]) {
            assert_eq!(p, copy);
        }
        assert_eq!(points[1], [10.0, 0.0, 0.0]);
    }

    #[test]
    fn a_singular_matrix_or_traced_intersection_is_refused() {
        let c = cv_curve(&SQUARE, 3).unwrap();
        let mut flat = MIRROR_Y;
        flat[1][1] = 0.0;
        assert_eq!(transform(&c, &flat), Err(Error::Argument));
        let mut projective = MIRROR_Y;
        projective[0][3] = 1.0;
        assert_eq!(transform(&c, &projective), Err(Error::Argument));
        let mut nan = MIRROR_Y;
        nan[3][0] = f64::NAN;
        assert_eq!(transform(&c, &nan), Err(Error::Argument));
        let line = Curve::Polyline {
            points: vec![[0.0; 3], [1.0, 0.0, 0.0]],
        };
        let plane = solidcore_record::brep::Surface::Plane {
            origin: [0.0; 3],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        let traced = Curve::SurfaceIntersection {
            surfaces: [Box::new(plane.clone()), Box::new(plane)],
            leader: Box::new(line),
            tolerance: 1e-5,
        };
        check_curve(&traced, &mut Budget::input()).unwrap();
        assert_eq!(transform(&traced, &MIRROR_Y), Err(Error::Argument));
    }

    #[test]
    fn transformed_record_curves_reject_bad_input_and_invalid_images() {
        let frame = solidcore_record::brep::Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        for curve in [
            Curve::Line {
                start: [f64::NAN, 0.0, 0.0],
                end: [1.0; 3],
            },
            Curve::Polyline { points: vec![] },
            Curve::Polyline {
                points: vec![[0.0; 3]; 2],
            },
            Curve::Circle {
                frame: frame.clone(),
                radius: -1.0,
            },
            Curve::Circle {
                frame: solidcore_record::brep::Frame {
                    x_axis: [2.0, 0.0, 0.0],
                    ..frame.clone()
                },
                radius: 1.0,
            },
            Curve::Ellipse {
                frame: solidcore_record::brep::Frame {
                    y_axis: [1.0, 0.0, 0.0],
                    ..frame.clone()
                },
                radii: [1.0, 2.0],
            },
        ] {
            assert_eq!(
                transform(&curve, &MIRROR_Y),
                Err(Error::Argument),
                "{curve:?}"
            );
        }
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1e-6, 0.0, 0.0],
        };
        let polyline = Curve::Polyline {
            points: vec![[0.0; 3], [1e-6, 0.0, 0.0]],
        };
        let mut far = MIRROR_Y;
        far[3][0] = 1e12;
        // The matrix is regular, but translation rounds the distinct endpoints together.
        for curve in [line, polyline] {
            check_curve(&curve, &mut Budget::input()).unwrap();
            assert_eq!(transform(&curve, &far), Err(Error::Argument));
        }
        far[3][0] = 2e12;
        for curve in [
            Curve::Line {
                start: [0.0; 3],
                end: [1.0; 3],
            },
            Curve::Polyline {
                points: vec![[0.0; 3], [1.0; 3]],
            },
            Curve::Circle {
                frame: frame.clone(),
                radius: 1.0,
            },
            Curve::Ellipse {
                frame,
                radii: [1.0, 2.0],
            },
        ] {
            assert_eq!(transform(&curve, &far), Err(Error::Argument));
        }
    }

    /// The kernel's default approximation tolerance of a traced curve: half its zone tolerance
    /// of 1e-5.
    const APPROX_TOL: f64 = 5e-6;

    /// The side view, z = f(x) in the plane y = 0: a cubic Bézier curve whose control points
    /// are evenly spaced in x, so x = 9 t; its slope |dz/dx| at most 1 (its polygon's).
    fn side() -> Curve {
        cv_curve(
            &[
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 2.0],
                [6.0, 0.0, -1.0],
                [9.0, 0.0, 1.0],
            ],
            3,
        )
        .unwrap()
    }

    /// The plan view, y = g(x) in the plane z = 0, x = shift - 3 + 15 t; |dy/dx| at most 0.6.
    fn plan(shift: f64) -> Curve {
        cv_curve(
            &[
                [shift - 3.0, 1.0, 0.0],
                [shift + 2.0, 4.0, 0.0],
                [shift + 7.0, 2.0, 0.0],
                [shift + 12.0, 5.0, 0.0],
            ],
            3,
        )
        .unwrap()
    }

    /// The point of the spline `c` at `t`, by the kernel's evaluator.
    fn at(c: &Curve, t: f64) -> [f64; 3] {
        let p = net_of(c)
            .unwrap()
            .eval(t, solidcore::nurbs::knots::Side::Left)
            .unwrap();
        [p.x, p.y, p.z]
    }

    #[test]
    fn a_side_and_a_plan_view_give_the_curve_on_both_extrusions() {
        let (a, b) = (side(), plan(0.0));
        let curves = two_view(&a, [0.0, 1.0, 0.0], &b, [0.0, 0.0, 2.0]).unwrap();
        assert!(!curves.is_empty());
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in &curves {
            let (Curve::Spline { knots, .. } | Curve::RationalSpline { knots, .. }) = c else {
                panic!("a spline: {c:?}")
            };
            let (t0, t1) = (knots[0], knots[knots.len() - 1]);
            for i in 0..=64 {
                let x = at(c, t0 + (t1 - t0) * f64::from(i) / 64.0);
                assert!(
                    (-APPROX_TOL..=9.0 + APPROX_TOL).contains(&x[0]),
                    "past the side view: {x:?}"
                );
                (lo, hi) = (lo.min(x[0]), hi.max(x[0]));
                // On the side view's extrusion along y: a gap measured along z is at most the
                // distance times sqrt(1 + slope²), below 1 + slope, the slope at most 1.
                let on_a = at(&a, (x[0] / 9.0).clamp(0.0, 1.0));
                assert!(
                    (on_a[2] - x[2]).abs() <= 2.0 * APPROX_TOL,
                    "{x:?} against {on_a:?}"
                );
                // On the plan view's extrusion along z, the slope at most 0.6.
                let on_b = at(&b, (x[0] + 3.0) / 15.0);
                assert!(
                    (on_b[1] - x[1]).abs() <= 1.6 * APPROX_TOL,
                    "{x:?} against {on_b:?}"
                );
            }
        }
        // The whole of the side view's run is seen.
        assert!(
            lo <= APPROX_TOL && hi >= 9.0 - APPROX_TOL,
            "from {lo} to {hi}"
        );
    }

    /// A side view in y = 0 (seen along y) and a plan view in z = 0 (seen along z) at model
    /// scale, about 170 mm across: quadratic Bézier curves, both increasing in x.
    const SIDE_Q: [[f64; 3]; 3] = [
        [-92.06693847750134, 0.0, -39.76423812596792],
        [0.0, 0.0, 18.451591211372346],
        [73.55298836314594, 0.0, 15.024361734430357],
    ];
    const PLAN_Q: [[f64; 3]; 3] = [
        [-16.758544054811637, -82.27159357644084, 0.0],
        [42.459806193714414, -83.42331426400659, 0.0],
        [76.37870944288886, -34.86770213654586, 0.0],
    ];

    /// The point of the quadratic Bézier curve `q` at `t` and its derivative, in Bernstein's
    /// form (none of the kernel's evaluators).
    fn bernstein(q: &[[f64; 3]; 3], t: f64) -> ([f64; 3], [f64; 3]) {
        let (b0, b1, b2) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
        (
            [0, 1, 2].map(|i| b0 * q[0][i] + b1 * q[1][i] + b2 * q[2][i]),
            [0, 1, 2]
                .map(|i| 2.0 * (1.0 - t) * (q[1][i] - q[0][i]) + 2.0 * t * (q[2][i] - q[1][i])),
        )
    }

    /// The parameter of `q` (increasing in x) where its x is `x`, by bisection on [0, 1].
    fn at_x(q: &[[f64; 3]; 3], x: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..100 {
            let m = 0.5 * (lo + hi);
            if bernstein(q, m).0[0] < x {
                lo = m;
            } else {
                hi = m;
            }
        }
        0.5 * (lo + hi)
    }

    /// The point at `t` of the record spline with `knots` and homogeneous points `pw`, by
    /// de Boor's algorithm (none of the kernel's evaluators).
    fn de_boor(knots: &[f64], pw: &[[f64; 4]], t: f64) -> [f64; 3] {
        let n = pw.len();
        let p = knots.len() - n - 1;
        let k = (p..n).rev().find(|&k| knots[k] <= t).unwrap_or(p);
        let mut d: Vec<[f64; 4]> = (0..=p).map(|j| pw[j + k - p]).collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let (lo, hi) = (knots[j + k - p], knots[j + 1 + k - r]);
                let alpha = (t - lo) / (hi - lo);
                d[j] = [0, 1, 2, 3].map(|i| (1.0 - alpha) * d[j - 1][i] + alpha * d[j][i]);
            }
        }
        let h = d[p];
        [h[0] / h[3], h[1] / h[3], h[2] / h[3]]
    }

    #[test]
    fn views_at_model_scale_give_the_curve_within_the_tolerance() {
        let side = cv_curve(&SIDE_Q, 2).unwrap();
        let plan = cv_curve(&PLAN_Q, 2).unwrap();
        let curves = two_view(&side, [0.0, 1.0, 0.0], &plan, [0.0, 0.0, 1.0]).unwrap();
        assert!(!curves.is_empty());
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in &curves {
            let (knots, pw): (&[f64], Vec<[f64; 4]>) = match c {
                Curve::Spline { knots, points } => (
                    knots,
                    points.iter().map(|&[x, y, z]| [x, y, z, 1.0]).collect(),
                ),
                Curve::RationalSpline { knots, homogeneous } => (knots, homogeneous.clone()),
                _ => panic!("a spline: {c:?}"),
            };
            let p = knots.len() - pw.len() - 1;
            let (t0, t1) = (knots[p], knots[pw.len()]);
            for i in 0..=512 {
                let x = de_boor(knots, &pw, t0 + (t1 - t0) * f64::from(i) / 512.0);
                (lo, hi) = (lo.min(x[0]), hi.max(x[0]));
                // A gap along the view's other axis is at most the distance times
                // sqrt(1 + slope²), below 1 + slope; twice the tolerance, as the intersector
                // checks its spans at interior samples.
                let (q, d) = bernstein(&SIDE_Q, at_x(&SIDE_Q, x[0]));
                let allowed = 2.0 * APPROX_TOL * (1.0 + (d[2] / d[0]).abs());
                assert!(
                    (q[2] - x[2]).abs() <= allowed,
                    "off the side view: {x:?} against {q:?}"
                );
                let (q, d) = bernstein(&PLAN_Q, at_x(&PLAN_Q, x[0]));
                let allowed = 2.0 * APPROX_TOL * (1.0 + (d[1] / d[0]).abs());
                assert!(
                    (q[1] - x[1]).abs() <= allowed,
                    "off the plan view: {x:?} against {q:?}"
                );
            }
        }
        // The overlap of the two runs is seen: from the plan view's start to the side view's end.
        assert!(
            (lo - PLAN_Q[0][0]).abs() <= 2.0 * APPROX_TOL
                && (hi - SIDE_Q[2][0]).abs() <= 2.0 * APPROX_TOL,
            "from {lo} to {hi}"
        );
    }

    #[test]
    fn parallel_directions_are_refused_and_views_apart_are_empty() {
        let (a, b) = (side(), plan(0.0));
        let y = [0.0, 1.0, 0.0];
        assert_eq!(two_view(&a, y, &b, [0.0, -2.0, 0.0]), Err(Error::Argument));
        assert_eq!(two_view(&a, y, &b, [0.0; 3]), Err(Error::Argument));
        assert_eq!(
            two_view(&a, y, &b, [f64::NAN, 0.0, 1.0]),
            Err(Error::Argument)
        );
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0; 3],
        };
        assert_eq!(
            two_view(&line, y, &b, [0.0, 0.0, 1.0]),
            Err(Error::Argument)
        );
        // The plan view moved to x in [20, 35], past the side view's [0, 9].
        assert_eq!(
            two_view(&a, y, &plan(23.0), [0.0, 0.0, 1.0]),
            Err(Error::Empty)
        );
    }

    #[test]
    fn an_arcs_comb_points_at_its_centre_with_the_inverse_radius() {
        // A quarter circle of radius 10 about (1, 2, 3) in its z plane, as a rational quadratic.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let (cx, cy, cz) = (1.0, 2.0, 3.0);
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [cx + 10.0, cy, cz, 1.0],
                [(cx + 10.0) * w, (cy + 10.0) * w, cz * w, w],
                [cx, cy + 10.0, cz, 1.0],
            ],
        };
        let comb = curve_comb(&arc, [0.0, 1.0], 9).unwrap();
        assert_eq!(comb.len(), 9);
        for t in &comb {
            let to_centre = [cx - t.at[0], cy - t.at[1], cz - t.at[2]];
            let r2 = to_centre.iter().map(|x| x * x).sum::<f64>();
            assert!((r2 - 100.0).abs() < 1e-7, "on the arc: r² = {r2}");
            for (k, d) in t.curvature.iter().zip(to_centre) {
                assert!(
                    (k - d / 100.0).abs() < 1e-9,
                    "κ N = (centre - p) / r²: {:?} at {:?}",
                    t.curvature,
                    t.at
                );
            }
        }
    }

    #[test]
    fn a_straight_splines_comb_is_zero_and_bad_counts_are_refused() {
        let line = cv_curve(&[[0.0; 3], [5.0, 5.0, 0.0], [10.0, 10.0, 0.0]], 2).unwrap();
        let comb = curve_comb(&line, [0.0, 1.0], 5).unwrap();
        assert_eq!(comb.len(), 5);
        assert!(
            comb.iter()
                .all(|t| t.curvature.iter().all(|k| k.abs() < 1e-12)),
            "{comb:?}"
        );
        assert_eq!(
            curve_comb(&line, [0.0, 1.0], MIN_COMB_TEETH - 1),
            Err(Error::Argument)
        );
        assert_eq!(
            curve_comb(&line, [0.0, 1.0], MAX_COMB_TEETH + 1),
            Err(Error::Argument)
        );
        assert_eq!(curve_comb(&line, [0.0, f64::NAN], 5), Err(Error::Argument));
    }

    /// The distance from `a` to `b`.
    fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y) * (x - y))
            .sum::<f64>()
            .sqrt()
    }

    /// `c`'s degree, control point count and knots, for a rational spline.
    fn rational(c: &Curve) -> (usize, &[[f64; 4]], &[f64]) {
        let Curve::RationalSpline { knots, homogeneous } = c else {
            panic!("a rational spline: {c:?}")
        };
        (knots.len() - homogeneous.len() - 1, homogeneous, knots)
    }

    /// Every one of 257 points of `c` across `[0, 1]` is `radius` from `centre` and in the
    /// plane through it square to `normal` (a unit vector), to `tol`.
    fn on_circle(c: &Curve, centre: [f64; 3], normal: [f64; 3], radius: f64, tol: f64) {
        for i in 0..=256 {
            let p = at(c, f64::from(i) / 256.0);
            let r = dist(p, centre);
            assert!(
                (r - radius).abs() <= tol,
                "at {i}: radius {r}, not {radius}"
            );
            let off: f64 = (0..3).map(|j| (p[j] - centre[j]) * normal[j]).sum();
            assert!(off.abs() <= tol, "at {i}: {off} off the plane");
        }
    }

    #[test]
    fn a_circle_is_an_exact_closed_rational_quadratic_on_its_plane() {
        let centre = [1.0, 2.0, 3.0];
        let c = circle(centre, [0.0, 0.0, 2.0], [3.0, 0.0, 0.0], 5.0).unwrap();
        let (degree, cvs, knots) = rational(&c);
        assert_eq!(degree, 2);
        assert_eq!((knots[0], knots[knots.len() - 1]), (0.0, 1.0));
        let (first, last) = (cvs[0], cvs[cvs.len() - 1]);
        assert!(
            first.iter().zip(last).all(|(a, b)| (a - b).abs() < 1e-12),
            "closed: {first:?} and {last:?}"
        );
        on_circle(&c, centre, [0.0, 0.0, 1.0], 5.0, 1e-12 * 10.0);
        // It starts on the reference and turns anticlockwise about the normal: a quarter of
        // the way round it is on y.
        let start = at(&c, 0.0);
        assert!(dist(start, [6.0, 2.0, 3.0]) < 1e-12 * 10.0, "{start:?}");
        let quarter = at(&c, 0.25);
        assert!(quarter[1] > 2.0 + 2.5, "{quarter:?}");
    }

    #[test]
    fn a_tilted_circle_lies_in_the_plane_square_to_its_normal() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let centre = [-4.0, 7.0, 0.5];
        let c = circle(centre, [0.0, 1.0, 1.0], [1.0, 0.0, 0.0], 12.0).unwrap();
        on_circle(&c, centre, [0.0, s, s], 12.0, 1e-12 * 20.0);
        assert!(dist(at(&c, 0.0), [8.0, 7.0, 0.5]) < 1e-12 * 20.0);
    }

    /// A helix of radius 10 rising 20 mm in 2 turns, placed with its frame's x along world Y, its
    /// y along world -X and its base at (1, 2, 5): it starts at (1, 12, 5), ends above it at
    /// (1, 12, 25), keeps 10 from the axis through (1, 2) and turns first toward the frame's y
    /// (world -X) when right-handed, toward its -y when left-handed.
    #[test]
    fn a_placed_helix_starts_on_its_frame_and_winds_on_its_cylinder() {
        let matrix = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 2.0, 5.0, 1.0],
        ];
        for right_handed in [true, false] {
            let c = helix(&matrix, 20.0, 10.0, 10.0, 2.0, right_handed).unwrap();
            let Curve::Spline { knots, .. } = &c else {
                panic!("a spline: {c:?}")
            };
            let (t0, t1) = (knots[0], knots[knots.len() - 1]);
            assert!(
                dist(at(&c, t0), [1.0, 12.0, 5.0]) < 1e-6,
                "{:?}",
                at(&c, t0)
            );
            assert!(
                dist(at(&c, t1), [1.0, 12.0, 25.0]) < 1e-6,
                "{:?}",
                at(&c, t1)
            );
            // Within the tolerance `helix` asks for: max(20, 10) * 1e-6.
            let tol = 20.0 * 1e-6;
            for i in 0..=200 {
                let p = at(&c, t0 + (t1 - t0) * f64::from(i) / 200.0);
                let r = ((p[0] - 1.0).powi(2) + (p[1] - 2.0).powi(2)).sqrt();
                assert!((r - 10.0).abs() < tol, "{i}: radius {r}");
                assert!(p[2] > 5.0 - tol && p[2] < 25.0 + tol, "{i}: {p:?}");
            }
            let early = at(&c, t0 + (t1 - t0) * 0.02);
            assert_eq!(early[0] < 1.0, right_handed, "{early:?}");
        }
    }

    /// A conical helix keeps its radius linear in its height.
    #[test]
    fn a_conical_helix_widens_with_its_height() {
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let c = helix(&identity, 10.0, 5.0, 15.0, 3.0, true).unwrap();
        let Curve::Spline { knots, .. } = &c else {
            panic!("a spline: {c:?}")
        };
        let (t0, t1) = (knots[0], knots[knots.len() - 1]);
        for i in 0..=100 {
            let p = at(&c, t0 + (t1 - t0) * f64::from(i) / 100.0);
            let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
            assert!((r - (5.0 + p[2])).abs() < 1e-4, "{i}: radius {r} at {p:?}");
        }
    }

    #[test]
    fn a_helix_with_bad_numbers_is_refused() {
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        for (h, r0, r1, t) in [
            (0.0, 1.0, 1.0, 1.0),
            (1.0, 0.0, 1.0, 1.0),
            (1.0, 1.0, -1.0, 1.0),
            (1.0, 1.0, 1.0, 0.0),
            (1.0, 1.0, 1.0, 500.0),
            (f64::NAN, 1.0, 1.0, 1.0),
            (1.0, 1.0, 1.0, f64::INFINITY),
        ] {
            assert_eq!(
                helix(&identity, h, r0, r1, t, true),
                Err(Error::Argument),
                "{h} {r0} {r1} {t}"
            );
        }
        let mut flat = identity;
        flat[2] = [0.0; 4];
        assert_eq!(helix(&flat, 1.0, 1.0, 1.0, 1.0, true), Err(Error::Argument));
    }

    #[test]
    fn a_circle_with_a_bad_radius_or_frame_is_refused() {
        let (o, z, x) = ([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        for r in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(circle(o, z, x, r), Err(Error::Argument), "{r}");
        }
        assert_eq!(circle(o, [0.0; 3], x, 1.0), Err(Error::Argument));
        assert_eq!(circle(o, z, [0.0; 3], 1.0), Err(Error::Argument));
        assert_eq!(circle(o, z, [0.0, 0.0, -3.0], 1.0), Err(Error::Argument));
        // the reference is not projected into the plane
        assert_eq!(circle(o, z, [1.0, 0.0, 1.0], 1.0), Err(Error::Argument));
        assert_eq!(
            circle([f64::NAN, 0.0, 0.0], z, x, 1.0),
            Err(Error::Argument)
        );
    }

    #[test]
    fn a_circle_through_three_points_has_their_centre_and_starts_on_the_first() {
        // (0, 0), (10, 0) and (0, 10) are on the circle about (5, 5) of radius sqrt 50.
        let picks = [[0.0, 0.0, 2.0], [10.0, 0.0, 2.0], [0.0, 10.0, 2.0]];
        let c = circle_through(picks).unwrap();
        let (degree, cvs, _) = rational(&c);
        assert_eq!(degree, 2);
        let (first, last) = (cvs[0], cvs[cvs.len() - 1]);
        assert!(
            first.iter().zip(last).all(|(a, b)| (a - b).abs() < 1e-12),
            "closed: {first:?} and {last:?}"
        );
        on_circle(&c, [5.0, 5.0, 2.0], [0.0, 0.0, 1.0], 50f64.sqrt(), 1e-11);
        assert!(dist(at(&c, 0.0), picks[0]) < 1e-11);
        assert!(dist(at(&c, 1.0), picks[0]) < 1e-11);
    }

    #[test]
    fn an_arc_through_three_points_runs_from_the_first_through_the_second_to_the_third() {
        // A half circle over the top, and three quarters round through the top and the left.
        let (east, north, west, south) = (
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [-10.0, 0.0, 0.0],
            [0.0, -10.0, 0.0],
        );
        let half = arc_through([east, north, west]).unwrap();
        assert_eq!(rational(&half).0, 2);
        on_circle(&half, [0.0; 3], [0.0, 0.0, 1.0], 10.0, 1e-11);
        assert!(dist(at(&half, 0.0), east) < 1e-11);
        assert!(dist(at(&half, 1.0), west) < 1e-11);
        // the kernel's half circle is two quarters: the joint is the top
        assert!(dist(at(&half, 0.5), north) < 1e-11, "{:?}", at(&half, 0.5));
        assert!((0..=64).all(|i| at(&half, f64::from(i) / 64.0)[1] > -1e-11));

        let most = arc_through([east, north, south]).unwrap();
        on_circle(&most, [0.0; 3], [0.0, 0.0, 1.0], 10.0, 1e-11);
        assert!(dist(at(&most, 0.0), east) < 1e-11);
        assert!(dist(at(&most, 1.0), south) < 1e-11);
        let samples: Vec<[f64; 3]> = (0..=256).map(|i| at(&most, f64::from(i) / 256.0)).collect();
        assert!(
            samples.iter().any(|p| dist(*p, west) < 0.5),
            "through the west"
        );
        assert!(
            samples.iter().all(|p| p[0] < 1e-11 || p[1] > -1e-11),
            "not the south-east"
        );
    }

    #[test]
    fn three_points_on_a_line_or_two_on_one_another_make_no_circle() {
        let line = [[0.0; 3], [1.0, 1.0, 1.0], [2.0, 2.0, 2.0]];
        assert_eq!(circle_through(line), Err(Error::Argument));
        assert_eq!(arc_through(line), Err(Error::Argument));
        let twice = [[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]];
        assert_eq!(circle_through(twice), Err(Error::Argument));
        assert_eq!(arc_through(twice), Err(Error::Argument));
        let nan = [[f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert_eq!(circle_through(nan), Err(Error::Argument));
    }

    /// A cubic of six control points, two interior knots, bending both ways.
    const WAVE: [[f64; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [1.0, 2.0, 0.0],
        [2.0, -1.0, 0.0],
        [3.0, 3.0, 0.0],
        [4.0, 0.0, 1.0],
        [5.0, 1.0, 0.0],
    ];

    /// The domain of a clamped spline: its first and last knot.
    fn domain(c: &Curve) -> [f64; 2] {
        let (Curve::Spline { knots, .. } | Curve::RationalSpline { knots, .. }) = c else {
            panic!("a spline: {c:?}")
        };
        [knots[0], knots[knots.len() - 1]]
    }

    /// The kernel's arc length bracket (control polygon over chord, halved to a depth of 20)
    /// is asked for [`MEASURE`] of the piece's size: what that depth reaches on these pieces.
    /// A straight piece is measured exactly (the kernel takes it as a line).
    const MEASURE: f64 = 1e-6;

    /// The arc length of `c` from `a` to `b`, by the kernel, within [`MEASURE`] of the piece's
    /// box diagonal.
    fn length(c: &Curve, a: f64, b: f64) -> solidcore::Result<f64> {
        net_of(c)
            .unwrap()
            .arc_length(a, b, MEASURE, ToleranceKind::Relative)
    }

    /// The point, first and second derivative of `c` at `t`, from the side `side`.
    fn jet(c: &Curve, t: f64, side: solidcore::nurbs::knots::Side) -> Vec<Vec3> {
        net_of(c).unwrap().derivs(t, side, 2).unwrap()
    }

    /// `a` and `b` are the same curve over `[0, 1]`: the same point at 201 parameters.
    fn same_on_unit(a: &Curve, b: &Curve, tol: f64) {
        for i in 0..=200 {
            let t = f64::from(i) / 200.0;
            let (p, q) = (at(a, t), at(b, t));
            assert!(dist(p, q) <= tol, "at {t}: {p:?} and {q:?}");
        }
    }

    #[test]
    fn a_linear_extension_is_straight_along_the_end_tangent_and_as_long_as_asked() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let longer = extend_curve(&c, CurveEndAt::End, 2.0, CurveExtension::Linear).unwrap();
        // the old curve is the old domain's: only the extension adds length
        same_on_unit(&c, &longer, 1e-12);
        let [lo, hi] = domain(&longer);
        assert_eq!(lo, 0.0);
        assert!(hi > 1.0, "{hi}");
        let grown = length(&longer, 1.0, hi);
        assert!(
            matches!(grown, Ok(l) if (l - 2.0).abs() < 1e-9),
            "{grown:?}"
        );
        // Straight on from the end along P5 - P4 = (1, 1, -1) / sqrt 3, the clamped end's tangent.
        let end = WAVE[5];
        let s = 1.0 / 3f64.sqrt();
        for i in 1..=20 {
            let t = 1.0 + (hi - 1.0) * f64::from(i) / 20.0;
            let p = at(&longer, t);
            let d = [p[0] - end[0], p[1] - end[1], p[2] - end[2]];
            let along = (d[0] + d[1] - d[2]) * s;
            let off = dist(d, [along * s, along * s, -along * s]);
            assert!(along > 0.0 && off < 1e-12, "at {t}: {p:?}");
        }
        let far = at(&longer, hi);
        assert!((dist(far, end) - 2.0).abs() < 1e-12, "{far:?}");
    }

    #[test]
    fn a_natural_extension_keeps_the_ends_curvature() {
        use solidcore::nurbs::knots::Side;
        let c = cv_curve(&WAVE, 3).unwrap();
        let longer = extend_curve(&c, CurveEndAt::Start, 1.5, CurveExtension::Natural).unwrap();
        same_on_unit(&c, &longer, 1e-12);
        let [lo, hi] = domain(&longer);
        assert!(lo < 0.0 && hi == 1.0, "{lo} {hi}");
        // the kernel's stop: within 3 % of the length asked; the measure within MEASURE of
        // the piece's diagonal, at most its length
        let grown = length(&longer, lo, 0.0);
        assert!(
            matches!(grown, Ok(l) if (l - 1.5).abs() <= 0.03 * 1.5 + MEASURE * 1.6),
            "{grown:?}"
        );
        // The start span's polynomial carries on: the point and its first two derivatives at
        // the old start are the same from the extension's side as on the curve.
        let (was, now) = (jet(&c, 0.0, Side::Right), jet(&longer, 0.0, Side::Left));
        for (a, b) in was.iter().zip(&now) {
            let gap = dist([a.x, a.y, a.z], [b.x, b.y, b.z]);
            assert!(gap < 1e-9 * (1.0 + a.length()), "{a:?} and {b:?}");
        }
    }

    #[test]
    fn both_ends_grow_and_the_curve_between_stays() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let longer = extend_curve(&c, CurveEndAt::Both, 1.0, CurveExtension::Linear).unwrap();
        same_on_unit(&c, &longer, 1e-12);
        let [lo, hi] = domain(&longer);
        assert!(lo < 0.0 && hi > 1.0, "{lo} {hi}");
        for (a, b) in [(lo, 0.0), (1.0, hi)] {
            let grown = length(&longer, a, b);
            assert!(
                matches!(grown, Ok(l) if (l - 1.0).abs() < 1e-9),
                "{grown:?}"
            );
        }
        // a rational arc keeps its circle under the extension
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        let more = extend_curve(&arc, CurveEndAt::End, 3.0, CurveExtension::Natural).unwrap();
        assert!(matches!(more, Curve::RationalSpline { .. }));
        same_on_unit(&arc, &more, 1e-12);
        let [_, hi] = domain(&more);
        for i in 0..=20 {
            let p = at(&more, 1.0 + (hi - 1.0) * f64::from(i) / 20.0);
            assert!(
                (dist(p, [0.0; 3]) - 10.0).abs() < 1e-9,
                "{p:?} off the circle"
            );
        }
    }

    #[test]
    fn a_closed_curve_or_a_bad_length_is_not_extended() {
        let c = cv_curve(&WAVE, 3).unwrap();
        for l in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                extend_curve(&c, CurveEndAt::End, l, CurveExtension::Linear),
                Err(Error::Argument),
                "{l}"
            );
        }
        let periodic = crate::curve_fit::closed_cv_curve(&SQUARE, 3).unwrap();
        assert_eq!(
            extend_curve(&periodic, CurveEndAt::End, 1.0, CurveExtension::Natural),
            Err(Error::Argument)
        );
        let mut ring = SQUARE.to_vec();
        ring.push(SQUARE[0]);
        let clamped_ring = cv_curve(&ring, 3).unwrap();
        assert_eq!(
            extend_curve(
                &clamped_ring,
                CurveEndAt::Start,
                1.0,
                CurveExtension::Linear
            ),
            Err(Error::Argument)
        );
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0; 3],
        };
        assert_eq!(
            extend_curve(&line, CurveEndAt::End, 1.0, CurveExtension::Linear),
            Err(Error::Argument)
        );
    }

    /// `length_and_midpoint` is `arc_length`, then `point_at_arc_length` at half that length, to
    /// the bit, and `None` where either refuses or the length is not positive.
    #[test]
    fn length_and_midpoint_is_the_two_queries_in_turn() {
        let arc = Curve::Circle {
            frame: solidcore_record::brep::Frame {
                origin: [5.0, 0.0, 2.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 10.0,
        };
        let line = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [40.0, 3.0, 1.0],
        };
        let bits =
            |found: Option<(f64, [f64; 3])>| found.map(|(l, m)| (l.to_bits(), m.map(f64::to_bits)));
        for (curve, interval) in [
            (&arc, Some([0.3, std::f64::consts::PI])),
            (&arc, None),
            (&line, Some([0.0, 1.0])),
        ] {
            let length = arc_length(curve, interval);
            assert!(length.is_ok(), "{length:?}");
            let expected = length.ok().and_then(|l| {
                Some((
                    l,
                    point_at_arc_length(curve, interval, false, l * 0.5)
                        .ok()?
                        .point,
                ))
            });
            let found = length_and_midpoint(curve, interval);
            assert!(found.is_some());
            assert_eq!(bits(found), bits(expected));
        }
        assert_eq!(arc_length(&arc, Some([1.0, 0.5])), Err(Error::Argument));
        assert_eq!(length_and_midpoint(&arc, Some([1.0, 0.5])), None);
        assert_eq!(length_and_midpoint(&line, Some([0.5, 0.5])), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
