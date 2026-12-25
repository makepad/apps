
    //! Tests for profile-segment placement and the loft it feeds.

    use super::*;
    use solidcore::geom::extent2d::Extent2d;
    use solidcore::geom::tol::ANG_TOL_DEG;
    use solidcore::surface::surface::Surface as KSurface;
    use solidcore_record::profile::Seg2;

    #[test]
    fn a_spline_path_is_not_certified_in_the_controlled_sweep() {
        let path = [controlled::Piece::Spline {
            degree: 2,
            points: vec![
                [0.0, 0.0, 0.0, 1.0],
                [1.0, 1.0, 0.0, 1.0],
                [2.0, 0.0, 0.0, 1.0],
            ],
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        }];
        let result = controlled::sweep_controlled(
            &[],
            [0.0, 0.0, 1.0],
            &path,
            &controlled::ControlledSweep::default(),
        );
        assert!(matches!(result, Err(Error::Unsupported(why))
            if why == "a spline path: not certified in the controlled sweep"));
    }

    #[test]
    fn a_polynomial_centerline_keeps_its_polynomial_derivative() {
        use solidcore::sweep::stations::Piece as KernelPiece;

        let piece = controlled::Piece::Spline {
            degree: 3,
            points: vec![
                [0.0, 0.0, 0.0, 1.0],
                [1.0, 1.0, 0.0, 1.0],
                [2.0, 1.0, 0.0, 1.0],
                [3.0, 0.0, 0.0, 1.0],
            ],
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        };
        let KernelPiece::Spline(curve) = controlled::kernel_piece(&piece).unwrap() else {
            panic!("a spline must remain a spline");
        };
        assert!(!curve.is_rational());
        let derivative = curve.rat_first_deriv().unwrap();
        // Differentiating a polynomial cubic gives a polynomial quadratic.
        assert!(!derivative.is_rational());
        assert_eq!(derivative.degree(), 2);
    }

    /// The end clearance test refuses only a crossing it finds. A disc of radius 1 leaning 60
    /// degrees, swept open along a path that comes back past its start 1.1 below it (up 10, a
    /// half turn of radius 5, down 6.1, a quarter turn of radius 5, back 15): its start rim
    /// passes through the returning tube, which the test finds with fuel enough. With too little
    /// fuel the test gives up, and that decides nothing: the sweep is kept, never refused for it
    /// (a sweep main builds must not fail because its clearance test ran out). Every fuel gives
    /// one or the other.
    #[test]
    fn an_end_clearance_test_that_runs_out_of_fuel_keeps_the_sweep() {
        use crate::fuel::{self, Fuel};
        let arc = |center: [f64; 3], reference: [f64; 3], end: f64| Curve::Arc {
            center,
            axis: [0.0, 0.0, -1.0],
            reference,
            radius: 5.0,
            start: 0.0,
            end,
        };
        let line = |start: [f64; 3], end: [f64; 3]| Curve::Line { start, end };
        let path = vec![
            line([0.0; 3], [0.0, 10.0, 0.0]),
            arc([5.0, 10.0, 0.0], [-1.0, 0.0, 0.0], PI),
            line([10.0, 10.0, 0.0], [10.0, 3.9, 0.0]),
            arc(
                [5.0, 3.9, 0.0],
                [1.0, 0.0, 0.0],
                std::f64::consts::FRAC_PI_2,
            ),
            line([5.0, -1.1, 0.0], [-10.0, -1.1, 0.0]),
        ];
        let (s, c) = (0.866_025_403_784_438_6, 0.5);
        let leaning = vec![Curve::Arc {
            center: [0.0; 3],
            axis: [s, c, 0.0],
            reference: [0.0, 0.0, 1.0],
            radius: 1.0,
            start: 0.0,
            end: std::f64::consts::TAU,
        }];
        let (open, placed) =
            curve_sweep(&leaning, &path, SweepFrame::Follow, false, Contract::Closed).unwrap();
        let found = ends_clear(&open, &leaning, &path, &placed);
        assert!(
            matches!(&found, Err(Error::Refused { reason, .. }) if *reason == RUNS_INTO_ITSELF),
            "with fuel enough the crossing is found: {found:?}"
        );
        let mut kept = 0;
        for limit in [
            0, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10_000,
        ] {
            let got = fuel::within(Fuel::Limit(limit), || {
                ends_clear(&open, &leaning, &path, &placed)
            });
            match got {
                Ok(()) => kept += 1,
                Err(Error::Refused { reason, .. }) if reason == RUNS_INTO_ITSELF => {}
                other => {
                    panic!("fuel {limit}: a test that gives up decides nothing, got {other:?}")
                }
            }
        }
        assert!(kept > 0, "some fuel runs the test out: it keeps the sweep");
        assert_eq!(
            fuel::within(Fuel::Limit(0), || ends_clear(
                &open, &leaning, &path, &placed
            )),
            Ok(())
        );
    }

    /// A 60 x 40 rounded rectangle (corner radius 8), closed, from the middle of its bottom
    /// line: Pappus' length 2 (44 + 24) + 4 (pi/2) 8.
    fn rounded_rectangle() -> (Vec<Curve>, f64) {
        let line = |a: [f64; 3], b: [f64; 3]| Curve::Line { start: a, end: b };
        let arc = |c: [f64; 3], r: [f64; 3]| Curve::Arc {
            center: c,
            axis: [0.0, 0.0, 1.0],
            reference: r,
            radius: 8.0,
            start: 0.0,
            end: std::f64::consts::FRAC_PI_2,
        };
        let path = vec![
            line([0.0, -20.0, 0.0], [22.0, -20.0, 0.0]),
            arc([22.0, -12.0, 0.0], [0.0, -1.0, 0.0]),
            line([30.0, -12.0, 0.0], [30.0, 12.0, 0.0]),
            arc([22.0, 12.0, 0.0], [1.0, 0.0, 0.0]),
            line([22.0, 20.0, 0.0], [-22.0, 20.0, 0.0]),
            arc([-22.0, 12.0, 0.0], [0.0, 1.0, 0.0]),
            line([-30.0, 12.0, 0.0], [-30.0, -12.0, 0.0]),
            arc([-22.0, -12.0, 0.0], [-1.0, 0.0, 0.0]),
            line([-22.0, -20.0, 0.0], [0.0, -20.0, 0.0]),
        ];
        (path, 2.0 * (44.0 + 24.0) + 16.0 * PI)
    }

    /// A `w` x `h` rectangle round the path's start (0, -20, 0), square to it, either way round.
    fn rectangle(w: f64, h: f64, backwards: bool) -> Vec<Curve> {
        let (y, z) = (w / 2.0, h / 2.0);
        let mut p = [
            [0.0, -20.0 - y, -z],
            [0.0, -20.0 + y, -z],
            [0.0, -20.0 + y, z],
            [0.0, -20.0 - y, z],
        ];
        if backwards {
            p.reverse();
        }
        (0..4)
            .map(|i| Curve::Line {
                start: p[i],
                end: p[(i + 1) % 4],
            })
            .collect()
    }

    /// A 4 x 3 rectangle with a 2 x 1 hole swept round a closed path of lines and arcs, which
    /// takes the exact sweep piece by piece: each loop is swept on its own and the hole's tube
    /// taken from the outer one's, so the solid is the area between them times the path's length
    /// (Pappus: both loops are centred on the path). Until each loop was swept on its own, every
    /// loop's tube bounded a solid of its own and the hole's added its volume; `curve_sweep`
    /// takes the holes the same way.
    #[test]
    fn a_profile_s_holes_are_taken_away_round_a_closed_path() {
        let (path, length) = rounded_rectangle();
        let expected = (12.0 - 2.0) * length;
        for backwards in [false, true] {
            let profile = [rectangle(4.0, 3.0, false), rectangle(2.0, 1.0, backwards)].concat();
            let (body, _, route) = sweep_placed(&profile, &path, SweepFrame::Follow, true).unwrap();
            assert_eq!(route, SweepRoute::Segments);
            let v = body.volume(1e-8).unwrap();
            assert!(
                (v - expected).abs() < 1e-4 * expected,
                "sweep_placed: {v}, not {expected}"
            );
            let (body, _) =
                curve_sweep(&profile, &path, SweepFrame::Follow, true, Contract::Closed).unwrap();
            let v = body.volume(1e-8).unwrap();
            assert!(
                (v - expected).abs() < 1e-4 * expected,
                "curve_sweep: {v}, not {expected}"
            );
        }
        // one loop is swept as before, whole
        let (body, ..) =
            sweep_placed(&rectangle(4.0, 3.0, false), &path, SweepFrame::Follow, true).unwrap();
        let v = body.volume(1e-8).unwrap();
        assert!((v - 12.0 * length).abs() < 1e-4 * 12.0 * length, "{v}");
    }

    /// A swept solid keeps the proof its result test made: `sweep_placed`'s, and `curve_sweep`'s
    /// under [`Contract::Proved`], so the next proved operation does not prove it again. Under
    /// [`Contract::Closed`] no proof is made, so none is held.
    #[test]
    fn a_proved_sweep_keeps_its_proof() {
        let (path, _) = rounded_rectangle();
        let profile = rectangle(4.0, 3.0, false);
        let (body, ..) = sweep_placed(&profile, &path, SweepFrame::Follow, true).unwrap();
        assert!(body.holds_proof(), "sweep_placed");
        // and with a hole, whose tube is taken from the outer loop's (the #30761 review)
        let holed = [rectangle(4.0, 3.0, false), rectangle(2.0, 1.0, false)].concat();
        let (body, _, route) = sweep_placed(&holed, &path, SweepFrame::Follow, true).unwrap();
        assert_eq!(route, SweepRoute::Segments);
        assert!(body.holds_proof(), "sweep_placed, holed");
        let (body, _) =
            curve_sweep(&profile, &path, SweepFrame::Follow, true, Contract::Proved).unwrap();
        assert!(body.holds_proof(), "curve_sweep, proved");
        let (body, _) =
            curve_sweep(&profile, &path, SweepFrame::Follow, true, Contract::Closed).unwrap();
        assert!(!body.holds_proof(), "curve_sweep, closed");
    }

    /// The four lines of a square profile with the given half-width, in order.
    fn square(half: f64) -> Vec<Seg2> {
        let p = [
            solidcore_record::Vec2::new(-half, -half),
            solidcore_record::Vec2::new(half, -half),
            solidcore_record::Vec2::new(half, half),
            solidcore_record::Vec2::new(-half, half),
        ];
        (0..4)
            .map(|i| Seg2::Line {
                a: p[i],
                b: p[(i + 1) % 4],
            })
            .collect()
    }

    /// A profile line and arc take the plane's origin, axes and normal.
    #[test]
    fn a_profile_line_and_arc_place_on_the_plane() {
        let line = Curve::from_seg2(
            &Seg2::Line {
                a: solidcore_record::Vec2::new(0.0, 0.0),
                b: solidcore_record::Vec2::new(2.0, 0.0),
            },
            &solidcore_record::Plane::XY,
        )
        .expect("line");
        assert!(matches!(
            line,
            Curve::Line {
                start: [0.0, 0.0, 0.0],
                end: [2.0, 0.0, 0.0]
            }
        ));

        let arc = Curve::from_seg2(
            &Seg2::Arc {
                center: solidcore_record::Vec2::new(0.0, 0.0),
                radius: 1.0,
                start: 0.0,
                sweep: std::f64::consts::FRAC_PI_2,
            },
            &solidcore_record::Plane::XY,
        )
        .expect("arc");
        let Curve::Arc {
            axis, start, end, ..
        } = arc
        else {
            panic!("arc");
        };
        assert_eq!(axis, [0.0, 0.0, 1.0]);
        assert!((end - start - std::f64::consts::FRAC_PI_2).abs() < 1.0e-12);
    }

    /// Cubic, conic and higher Bézier segments become NURBS curves.
    #[test]
    fn curved_profile_segments_become_nurbs() {
        let v = |x, y| solidcore_record::Vec2::new(x, y);
        let cubic = Curve::from_seg2(
            &Seg2::Cubic {
                p0: v(0.0, 0.0),
                p1: v(1.0, 0.0),
                p2: v(1.0, 1.0),
                p3: v(0.0, 1.0),
            },
            &solidcore_record::Plane::XY,
        )
        .expect("cubic");
        let Curve::Nurbs {
            degree,
            points,
            knots,
        } = cubic
        else {
            panic!("cubic is a NURBS");
        };
        assert_eq!(degree, 3);
        assert_eq!(points.len(), 4);
        assert_eq!(knots, [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(points[1], [1.0, 0.0, 0.0, 1.0]);

        let conic = Curve::from_seg2(
            &Seg2::Conic {
                a: v(0.0, 0.0),
                apex: v(1.0, 1.0),
                b: v(2.0, 0.0),
                w: 0.5,
            },
            &solidcore_record::Plane::XY,
        )
        .expect("conic");
        let Curve::Nurbs {
            degree,
            points,
            knots,
        } = conic
        else {
            panic!("conic is a NURBS");
        };
        assert_eq!(degree, 2);
        assert_eq!(points[1], [1.0, 1.0, 0.0, 0.5]);
        assert_eq!(knots, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        // At t = 1/2 the rational quadratic's Euclidean point is
        // (a + 2 w apex + b) / (2 + 2 w), with the ends at weight 1.
        let at = |index: usize| points[index][..3].to_vec();
        let weight = points[1][3];
        let mid = [
            (at(0)[0] + 2.0 * weight * at(1)[0] + at(2)[0]) / (2.0 + 2.0 * weight),
            (at(0)[1] + 2.0 * weight * at(1)[1] + at(2)[1]) / (2.0 + 2.0 * weight),
            (at(0)[2] + 2.0 * weight * at(1)[2] + at(2)[2]) / (2.0 + 2.0 * weight),
        ];
        assert!((mid[0] - 1.0).abs() < 1.0e-12);
        assert!((mid[1] - 1.0 / 3.0).abs() < 1.0e-12);

        let mut bezier_points = [v(0.0, 0.0); solidcore_record::MAX_BEZIER_CTRL];
        for (index, point) in bezier_points.iter_mut().enumerate().take(5) {
            *point = v(index as f64, 0.0);
        }
        let bezier = Curve::from_seg2(
            &Seg2::Bezier {
                n: 4,
                p: bezier_points,
            },
            &solidcore_record::Plane::XY,
        )
        .expect("bezier");
        let Curve::Nurbs {
            degree,
            points,
            knots,
        } = bezier
        else {
            panic!("bezier is a NURBS");
        };
        assert_eq!(degree, 4);
        assert_eq!(points.len(), 5);
        assert_eq!(points[4], [4.0, 0.0, 0.0, 1.0]);
        assert_eq!(knots.len(), 10);

        assert!(Curve::from_seg2(
            &Seg2::Bezier {
                n: 0,
                p: bezier_points,
            },
            &solidcore_record::Plane::XY,
        )
        .is_none());
        assert!(Curve::from_seg2(
            &Seg2::Conic {
                a: v(0.0, 0.0),
                apex: v(1.0, 1.0),
                b: v(2.0, 0.0),
                w: 0.0,
            },
            &solidcore_record::Plane::XY,
        )
        .is_none());
    }

    /// Two square profile sections loft into the expected closed box.
    #[test]
    fn two_profile_sections_loft_to_a_closed_box() {
        let lower: Vec<Curve> = square(2.0)
            .iter()
            .map(|s| Curve::from_seg2(s, &solidcore_record::Plane::XY).expect("lower"))
            .collect();
        let upper: Vec<Curve> = square(2.0)
            .iter()
            .map(|s| {
                Curve::from_seg2(
                    s,
                    &solidcore_record::Plane {
                        origin: solidcore_record::Vec3::new(0.0, 0.0, 6.0),
                        ..solidcore_record::Plane::XY
                    },
                )
                .expect("upper")
            })
            .collect();
        let body = loft(&[lower, upper], 1, true).expect("loft");
        assert_eq!(body.counts().expect("counts"), [6, 12, 8]);
        assert!((body.volume(1.0e-3).expect("volume") - 96.0).abs() < 1.0e-6);
    }

    /// The issue's three YZ rectangles, with only their top corners rounded.
    /// The 50, 2, 2 mm top widths interpolate below zero between sections;
    /// equal radii keep a positive width and must still build.
    #[test]
    fn rounded_rectangle_loft_refuses_walls_crossing_between_sections() {
        fn section(x: f64, top: f64, r: f64) -> Vec<Curve> {
            let line = |y0, z0, y1, z1| Curve::Line {
                start: [x, y0, z0],
                end: [x, y1, z1],
            };
            let arc = |y, start, end| Curve::Arc {
                center: [x, y, top - r],
                axis: [1.0, 0.0, 0.0],
                reference: [0.0, 1.0, 0.0],
                radius: r,
                start,
                end,
            };
            let half = std::f64::consts::FRAC_PI_2;
            vec![
                line(-68.0, -60.0, 68.0, -60.0),
                line(68.0, -60.0, 68.0, top - r),
                arc(68.0 - r, 0.0, half),
                line(68.0 - r, top, -68.0 + r, top),
                arc(-68.0 + r, half, 2.0 * half),
                line(-68.0, top - r, -68.0, -60.0),
            ]
        }
        let sections = [
            section(70.0, 97.6, 43.0),
            section(120.0, 182.6, 67.0),
            section(200.0, 357.6, 67.0),
        ];
        // The crossing refusal belongs to Loft, not to the shared skin constructor
        // used by blends and corner patches. The same inputs still build a general skin.
        let mut kernel = Kernel::default();
        let all: Vec<Curve> = sections.iter().flatten().cloned().collect();
        let made = parse(&kernel, &all).expect("section curves");
        let counts: Vec<usize> = sections.iter().map(Vec::len).collect();
        create_skin_primitive_with_ends(
            &mut kernel,
            &counts,
            &made.refs(),
            2,
            true,
            [SkinEnd::Free; 2],
            SkinStarts::default(),
        )
        .expect("general skin retains its acceptance rules");
        let error = loft(&sections, 2, true).expect_err("the top wall reverses");
        let message = error.to_string();
        assert!(message.contains("walls cross"), "{message}");
        assert!(message.contains("widen"), "{message}");
        let valid = [
            section(70.0, 97.6, 43.0),
            section(120.0, 182.6, 43.0),
            section(200.0, 357.6, 43.0),
        ];
        assert!(loft(&valid, 2, true).is_ok());
    }

    /// The closed outline through `corners` at `x`.
    fn outline(x: f64, corners: &[[f64; 2]]) -> Vec<Curve> {
        let next = corners.iter().cycle().skip(1);
        corners
            .iter()
            .zip(next)
            .map(|(a, b)| Curve::Line {
                start: [x, a[0], a[1]],
                end: [x, b[0], b[1]],
            })
            .collect()
    }

    /// A step whose corner moves past the wall below it turns the step's edge round, but the walls
    /// at its ends leave it to opposite sides, so the outline is a plain step at every station and
    /// the loft builds. Its width w and step height h are the quadratics through the three
    /// sections, 60 mm apart in all, and its volume is 60 times the mean of 10 h + w (10 - h).
    #[test]
    fn a_loft_of_a_step_whose_corner_passes_the_wall_below_it_builds() {
        for (w, h, volume) in [
            ([8.0, 12.0, 8.0], [5.0, 7.0, 5.0], 6104.0),
            ([8.0, 11.0, 14.0], [5.0, 6.0, 5.0], 6260.0),
            ([12.0, 8.0, 12.0], [4.0, 5.0, 5.0], 5804.0),
        ] {
            let sections: Vec<Vec<Curve>> = [0.0, 30.0, 60.0]
                .into_iter()
                .zip(w.into_iter().zip(h))
                .map(|(x, (w, h))| {
                    let step = [
                        [0.0, 0.0],
                        [10.0, 0.0],
                        [10.0, h],
                        [w, h],
                        [w, 10.0],
                        [0.0, 10.0],
                    ];
                    outline(x, &step)
                })
                .collect();
            let body = loft(&sections, 2, true).expect("a step never crosses itself");
            let got = body.volume(1.0e-3).expect("volume");
            assert!(
                (got - volume).abs() < 0.01,
                "{w:?} {h:?}: {got} for {volume}"
            );
        }
    }

    /// The bottom of a slot turns round between the last two sections (its width 8, 0.2, and 0.2 is
    /// a quadratic that dips below zero), and the slot's walls both stand on the same side of it, so
    /// they pass through each other. One of them is flat, a plane by the time the loft is made.
    #[test]
    fn a_loft_of_a_slot_whose_walls_pass_through_each_other_is_refused() {
        let slot = |x, width: f64, h: f64| {
            let right = 6.0 + width;
            outline(
                x,
                &[
                    [0.0, 0.0],
                    [20.0, 0.0],
                    [20.0, 10.0],
                    [right, 10.0],
                    [right, h],
                    [6.0, h],
                    [6.0, 10.0],
                    [0.0, 10.0],
                ],
            )
        };
        let sections = [
            slot(0.0, 8.0, 5.0),
            slot(30.0, 0.2, 3.0),
            slot(60.0, 0.2, 5.0),
        ];
        let message = loft(&sections, 2, true)
            .expect_err("the slot's walls cross")
            .to_string();
        assert!(message.contains("walls cross"), "{message}");
    }

    /// A plate 60 wide from `up` to `up + 30` at `x`, with a V-groove down to `up + floor`:
    /// its flat floor `width` wide, its mouth 10 wider.
    fn grooved(x: f64, width: f64, floor: f64, up: f64) -> Vec<Curve> {
        let (f, top) = (width / 2.0, up + 30.0);
        outline(
            x,
            &[
                [-30.0, up],
                [30.0, up],
                [30.0, top],
                [f + 5.0, top],
                [f, up + floor],
                [-f, up + floor],
                [-f - 5.0, top],
                [-30.0, top],
            ],
        )
    }

    /// The quadratic across three sections is one parabola, through the middle section at a
    /// parameter u that is near 1/2 (the sections are 30 apart and differ by at most a few mm).
    /// Through the floor widths a, b, b it is b + (a - b)(t - u)(t - 1)/u, least at
    /// t = (1 + u)/2, where it is b - (a - b)(1 - u)^2/(4u). For 10, 0.5, 0.5 and u = 1/2 that
    /// is 0.5 - 9.5/8 = -0.69: the floor's ends pass each other, and both sides of the groove
    /// leave it upwards, so they cross. It stays negative for every u below 0.8. For 10, 5, 5 it
    /// is 5 - 5/8 = 4.4, and the groove stays open.
    #[test]
    fn a_loft_of_a_groove_whose_flat_floor_turns_round_is_refused() {
        let sections = |widths: [f64; 3], floors: [f64; 3], up: f64| -> Vec<Vec<Curve>> {
            [0.0, 30.0, 60.0]
                .into_iter()
                .zip(widths.into_iter().zip(floors))
                .map(|(x, (width, floor))| grooved(x, width, floor, up))
                .collect()
        };
        // A floor at one height is a plane; one at 12, 18 and 15 is a curved wall, whose
        // equal coordinates rounding can part, more or less with where the sections lie.
        for floors in [[15.0, 15.0, 15.0], [12.0, 18.0, 15.0]] {
            for up in [0.0, 5.0] {
                let message = loft(&sections([10.0, 0.5, 0.5], floors, up), 2, true)
                    .expect_err("the groove's sides cross")
                    .to_string();
                assert!(
                    message.contains("walls cross"),
                    "{floors:?} {up}: {message}"
                );
                let open = loft(&sections([10.0, 5.0, 5.0], floors, up), 2, true);
                assert!(open.is_ok(), "{floors:?} {up}: {:?}", open.err());
            }
        }
    }

    /// `section`, of lines at one x, turned by `degrees` about the x axis.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test turns its input, within rounding"
    )]
    fn turned(mut section: Vec<Curve>, degrees: f64) -> Vec<Curve> {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turn = |p: &mut [f64; 3]| {
            let [x, y, z] = *p;
            *p = [x, cos * y - sin * z, sin * y + cos * z];
        };
        for curve in &mut section {
            if let Curve::Line { start, end } = curve {
                turn(start);
                turn(end);
            }
        }
        section
    }

    /// Turning every section alike turns the loft with them, so the groove whose sides cross (the
    /// test above) is refused at every angle, and the open one has one volume at every angle. So
    /// has the step whose edge turns round with its walls leaving to opposite sides, 6104 mm³ as
    /// in its own test.
    #[test]
    fn a_loft_whose_flat_wall_turns_round_is_judged_alike_at_every_angle() {
        let groove = |width: f64, degrees: f64| -> Vec<Vec<Curve>> {
            [(0.0, 10.0), (30.0, width), (60.0, width)]
                .into_iter()
                .map(|(x, w)| turned(grooved(x, w, 15.0, 0.0), degrees))
                .collect()
        };
        let step = |degrees: f64| -> Vec<Vec<Curve>> {
            [(0.0, 8.0, 5.0), (30.0, 12.0, 7.0), (60.0, 8.0, 5.0)]
                .into_iter()
                .map(|(x, w, h)| {
                    let corners = [
                        [0.0, 0.0],
                        [10.0, 0.0],
                        [10.0, h],
                        [w, h],
                        [w, 10.0],
                        [0.0, 10.0],
                    ];
                    turned(outline(x, &corners), degrees)
                })
                .collect()
        };
        let volume = |sections: &[Vec<Curve>]| {
            let body = loft(sections, 2, true).expect("nothing crosses");
            body.volume(1.0e-3).expect("volume")
        };
        let open = volume(&groove(5.0, 0.0));
        for degrees in [0.0, 17.0, 90.0] {
            let message = loft(&groove(0.5, degrees), 2, true)
                .expect_err("the groove's sides cross")
                .to_string();
            assert!(message.contains("walls cross"), "{degrees}: {message}");
            let got = volume(&groove(5.0, degrees));
            assert!((got - open).abs() < 0.01, "{degrees}: {got} for {open}");
            let got = volume(&step(degrees));
            assert!((got - 6104.0).abs() < 0.01, "{degrees}: {got}");
        }
    }

    /// The plate 60 by 30 with a V-groove 15 deep and 30 wide at its mouth, its flat floor `floor`
    /// wide at each of the sections at z = 0, 30 and 60, turned by `degrees` in its sketches, every
    /// corner then rounded to `decimals` places, as a person types it.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test turns its input, within rounding"
    )]
    fn typed_groove(floor: [f64; 3], degrees: f64, decimals: i32) -> Vec<Vec<Curve>> {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let scale = (0..decimals).fold(1.0, |scale, _| scale * 10.0);
        [0.0, 30.0, 60.0]
            .into_iter()
            .zip(floor)
            .map(|(z, width)| {
                let f = width / 2.0;
                let corners = [
                    [-30.0, -15.0],
                    [30.0, -15.0],
                    [30.0, 15.0],
                    [15.0, 15.0],
                    [f, 0.0],
                    [-f, 0.0],
                    [-15.0, 15.0],
                    [-30.0, 15.0],
                ]
                .map(|[x, y]: [f64; 2]| {
                    let typed = |value: f64| (value * scale).round() / scale;
                    [typed(cos * x - sin * y), typed(sin * x + cos * y), z]
                });
                corners
                    .iter()
                    .zip(corners.iter().cycle().skip(1))
                    .map(|(a, b)| Curve::Line { start: *a, end: *b })
                    .collect()
            })
            .collect()
    }

    /// Rounded corners leave the floor's direction a little different from section to section (at
    /// 17 degrees and 4 places by 1e-5 radians), but its width is still the parabola through 10,
    /// 0.5 and 0.5, -0.69 at its least, and both sides of the groove leave it upwards: they cross.
    #[test]
    fn a_loft_of_a_groove_typed_as_rounded_numbers_is_refused_when_its_sides_cross() {
        for degrees in [17.0, 33.0] {
            for decimals in [2, 3, 4, 6] {
                let message = loft(&typed_groove([10.0, 0.5, 0.5], degrees, decimals), 2, true)
                    .expect_err("the groove's sides cross")
                    .to_string();
                assert!(
                    message.contains("walls cross"),
                    "{degrees} {decimals}: {message}"
                );
            }
        }
    }

    /// The floor narrows through 10, 2.6 and 0.01: about 9.62 t² - 19.61 t + 10, which stays above
    /// 0 up to t = 1, so nothing turns round. The section's area is 1800 - 15 (30 + w)/2 =
    /// 1575 - 7.5 w, and with the mean of w 3.40 the volume is 60 (1575 - 25.5) = 92 969.
    #[test]
    fn a_loft_of_a_groove_narrowing_to_nearly_nothing_builds() {
        for (degrees, decimals) in [(0.0, 4), (17.0, 4), (33.0, 3)] {
            let body = loft(&typed_groove([10.0, 2.6, 0.01], degrees, decimals), 2, true)
                .expect("the sides stay apart");
            let got = body.volume(1.0e-3).expect("volume");
            assert!((got - 92_969.0).abs() < 30.0, "{degrees}: {got}");
        }
    }

    /// A square of side 20 turned 40 degrees from each section to the next, three sections 30
    /// apart: its edges turn round through 80 degrees, rightly. Equal turns space the middle
    /// section at parameter 1/2, so x = 60t, and with tau = 2t - 1 the corners at t are those of
    /// the middle square under [[a, -b], [b, a]], a = 1 - k tau², b = tau sin 40, k = 1 - cos 40.
    /// Its area is 400 (a² + b²) = 400 (1 - 2k tau² + k² tau⁴ + k (2 - k) tau²), whose mean over
    /// tau in [-1, 1] is 400 (1 - 2k²/15). So V = 24000 (1 - 2k²/15) = 23824.85.
    #[test]
    fn a_loft_of_a_twisted_square_builds() {
        let square = [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]];
        let sections: Vec<Vec<Curve>> = [(0.0, -40.0), (30.0, 0.0), (60.0, 40.0)]
            .into_iter()
            .map(|(x, degrees)| turned(outline(x, &square), degrees))
            .collect();
        let body = loft(&sections, 2, true).expect("a twisted square never crosses itself");
        let got = body.volume(1.0e-3).expect("volume");
        assert!((got - 23_824.85).abs() < 0.1, "{got}");
    }

    /// A spline beside the axis (its plane misses it), revolved a whole turn, is a valid band
    /// whatever its knots start at: with parameter 0 inside them, the revolution's frame faces
    /// the point there and not the profile's start, from which its angles are measured.
    #[test]
    fn a_profile_beside_the_axis_revolves_whatever_its_knots() {
        for start in [0.0, -1.0] {
            let profile = [Curve::Nurbs {
                degree: 3,
                points: vec![
                    [2.0, -3.0, -3.0, 1.0],
                    [2.0, -1.0, -1.0, 1.0],
                    [2.5, 1.0, 1.0, 1.0],
                    [2.0, 3.0, 3.0, 1.0],
                ],
                knots: vec![start, start, start, start, 1.0, 1.0, 1.0, 1.0],
            }];
            let band = revolve(&profile, [0.0; 3], [0.0, 0.0, 1.0], 2.0 * PI, false).unwrap();
            let report = band.check(crate::CheckLevel::All).unwrap();
            assert!(report.is_valid(), "knots from {start}: {report}");
        }
    }

    /// A whole circle touching the revolve axis must not depend on the position of its seam.
    #[test]
    fn full_tangent_circle_revolve_is_independent_of_profile_seam() {
        let radius = 10.0;
        for (centre, reference) in [
            (-10.0, [1.0, 0.0, 0.0]),
            (10.01, [1.0, 0.0, 0.0]),
            (10.0, [-1.0, 0.0, 0.0]),
            (10.0, [1.0, 0.0, 0.0]),
            (10.0, [0.0, 0.0, 1.0]),
            (10.0000000001, [1.0, 0.0, 0.0]),
        ] {
            let circle = [Curve::Arc {
                center: [centre, 0.0, 15.91],
                axis: [0.0, -1.0, 0.0],
                reference,
                radius,
                start: 0.0,
                end: 2.0 * PI,
            }];
            let body = revolve(&circle, [0.0; 3], [0.0, 0.0, -1.0], 2.0 * PI, true).unwrap_or_else(
                |error| panic!("centre {centre}, reference {reference:?}: {error}"),
            );
            body.check_solid().unwrap_or_else(|error| {
                panic!("centre {centre}, reference {reference:?}: {error}")
            });
            assert_eq!(body.solid_count().expect("solid count"), 1);
            let volume = body.volume(1.0e-3).expect("volume");
            let expected = 2.0 * PI * PI * centre.abs() * radius * radius;
            assert!((volume - expected).abs() < 1.0e-3, "{volume} vs {expected}");
        }
    }

    /// #22655: a sweep's plain call tests its solid for closure only ([`finish_closed`],
    /// `Contract::Closed`), so it decides no volume sign. Since #21968 every extrusion and
    /// revolution SolidCraft made, a cut's tools among them, was proved valid and facing out,
    /// one decided volume sign each, and nothing read the proof. Counted on the kernel, so the
    /// same on every machine. A caller that wants the proof asks for it: `check_solid` on the
    /// same body decides one.
    #[test]
    fn a_plain_sweep_decides_no_volume_sign() {
        use crate::session::counted;
        use solidcore::kernel::WorkCounters;
        const Z: [f64; 3] = [0.0, 0.0, 1.0];
        let circle = [Curve::Arc {
            center: [0.0, 0.0, 0.0],
            axis: Z,
            reference: [1.0, 0.0, 0.0],
            radius: 3.0,
            start: 0.0,
            end: 2.0 * PI,
        }];
        let (cylinder, decided) = counted(WorkCounters::volume_sign_decisions, || {
            extrude(&circle, Z, 2.0, 0.0, DraftCorner::default(), true)
        });
        let cylinder = cylinder.expect("extrude");
        assert_eq!(decided, 0, "the extrusion");
        // x 10 to 20, z 0 to 30 in the XZ plane, turned 270 degrees about Z
        let p = [[10.0, 0.0], [20.0, 0.0], [20.0, 30.0], [10.0, 30.0]];
        let rectangle: Vec<Curve> = (0..4)
            .map(|i| Curve::Line {
                start: [p[i][0], 0.0, p[i][1]],
                end: [p[(i + 1) % 4][0], 0.0, p[(i + 1) % 4][1]],
            })
            .collect();
        let (ring, decided) = counted(WorkCounters::volume_sign_decisions, || {
            revolve(&rectangle, [0.0; 3], Z, 1.5 * PI, true)
        });
        ring.expect("revolve");
        assert_eq!(decided, 0, "the revolution");
        let (checked, decided) = counted(WorkCounters::volume_sign_decisions, || {
            cylinder.check_solid()
        });
        assert_eq!(checked, Ok(()));
        assert_eq!(decided, 1, "the proof asked for");
    }

    /// The single face of a loft sheet with its surface, its domain and its surface's natural
    /// box.
    fn only_face(sheet: &Body) -> (KSurface, Extent2d, Extent2d) {
        let k = Kernel::default();
        let b = sheet.lock();
        let faces = solidcore::topology::brep::p1::faces(&b, None).unwrap();
        assert_eq!(faces.len(), 1);
        let face = b.face(faces[0]).unwrap();
        let surface = face.surface.clone().unwrap();
        let natural = surface.natural_uv_domain_with_nurb(&k).unwrap();
        (surface, face.uv_domain, natural)
    }

    /// One patch of an oloid of radius 30 (#30146): its end rulings are tangent to both arcs,
    /// so the ruled surface through the arcs has flat corners there, which the check refuses.
    /// The loft continues the surface past its two end rulings (its v sides) and no further:
    /// the face keeps its own domain, inside which its trims and spans lie, and over it the
    /// surface is still the ruled surface between the arcs (straight in u, its u sides on the
    /// arcs).
    #[test]
    fn an_oloid_patch_lofts_off_its_flat_corners() {
        let r = 30.0;
        let arc = |center: [f64; 3], axis: [f64; 3], start: f64, end: f64| Curve::Arc {
            center,
            axis,
            reference: [1.0, 0.0, 0.0],
            radius: r,
            start,
            end,
        };
        let one = arc([-r / 2.0, 0.0, 0.0], [0.0, -1.0, 0.0], PI / 3.0, PI);
        let two = arc([r / 2.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0.0, 2.0 * PI / 3.0);
        let (sheet, _) = loft_sheet(&[vec![one], vec![two]], 1).expect("the patch lofts");
        let k = Kernel::default();
        let (surface, domain, natural) = only_face(&sheet);
        assert_eq!(
            surface.flat_corners(&k, ANG_TOL_DEG, false).unwrap().flags,
            0
        );
        // over the face: its u sides on the arcs (the sections), each ruling straight in u
        let at = |u: f64, v: f64| {
            surface
                .evaluate_point(&k, solidcore::math::Point2::new(u, v))
                .unwrap()
        };
        for i in 0..=8 {
            let v = domain.v_min() + (domain.v_max() - domain.v_min()) * f64::from(i) / 8.0;
            let (p, q) = (at(domain.u_min(), v), at(domain.u_max(), v));
            let (a, c) = (p.x + r / 2.0, p.z);
            assert!(p.y.abs() < 1e-9 && (a * a + c * c - r * r).abs() < 1e-9 * r);
            let (a, c) = (q.x - r / 2.0, q.y);
            assert!(q.z.abs() < 1e-9 && (a * a + c * c - r * r).abs() < 1e-9 * r);
            for j in 1..8 {
                let t = f64::from(j) / 8.0;
                let u = domain.u_min() + (domain.u_max() - domain.u_min()) * t;
                let on = p + (q - p) * t;
                let d = at(u, v) - on;
                assert!(
                    d.x.abs().max(d.y.abs()).max(d.z.abs()) < 1e-9,
                    "u {u} v {v}"
                );
            }
        }
        // the surface runs on past both end rulings (v), not past the sections (u)
        assert!(natural.v_min() < domain.v_min() && domain.v_max() < natural.v_max());
        assert_eq!(
            (natural.u_min(), natural.u_max()),
            (domain.u_min(), domain.u_max())
        );
        // the face covers what its trims bound, not the continuation
        let mut b = sheet.lock();
        let f = solidcore::topology::brep::p1::faces(&b, None).unwrap()[0];
        let fu = solidcore::topology::face::p2::upward_faceuse(&b, f)
            .unwrap()
            .unwrap();
        let mut trimmed =
            solidcore::topology::face::p4::TrimmedFace::new(&k, &mut b, f, fu).unwrap();
        let [[u0, u1], [v0, v1]] = trimmed.uv_bounds();
        assert_eq!(
            [[u0, u1], [v0, v1]],
            [
                [domain.u_min(), domain.u_max()],
                [domain.v_min(), domain.v_max()]
            ]
        );
        assert_eq!(trimmed.v_spans(0.5 * (u0 + u1)).unwrap(), vec![[v0, v1]]);
    }

    /// A loft whose rulings meet its sections at an angle has no flat corner: its surface is
    /// not continued, the face's domain is its surface's natural box.
    #[test]
    fn a_loft_without_a_flat_corner_keeps_its_surface() {
        let arc = |z: f64, radius: f64| Curve::Arc {
            center: [0.0, 0.0, z],
            axis: [0.0, 0.0, 1.0],
            reference: [1.0, 0.0, 0.0],
            radius,
            start: 0.0,
            end: PI / 2.0,
        };
        let (sheet, _) =
            loft_sheet(&[vec![arc(0.0, 20.0)], vec![arc(10.0, 10.0)]], 1).expect("the loft");
        let (_, domain, natural) = only_face(&sheet);
        assert_eq!(
            [
                domain.u_min(),
                domain.u_max(),
                domain.v_min(),
                domain.v_max()
            ],
            [
                natural.u_min(),
                natural.u_max(),
                natural.v_min(),
                natural.v_max()
            ]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
