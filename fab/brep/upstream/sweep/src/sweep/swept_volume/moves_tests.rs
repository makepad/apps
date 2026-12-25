
    use super::*;
    use crate::math::det;

    /// The bounds over a stretch hold at every instant of it for points anywhere within the
    /// radius: the first four derivatives by differences of the points' places, for a slide, a
    /// screw and two turns done together.
    #[test]
    fn the_bounds_hold_over_the_stretch() {
        let moves = Moves {
            steps: vec![
                Motion::Turn {
                    point: [1.0, 2.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                    angle: -9.0,
                },
                Motion::Slide {
                    by: [3.0, -1.0, 2.0],
                },
                Motion::Screw {
                    point: [0.0, -4.0, 1.0],
                    axis: [0.0, 1.0, 0.0],
                    angle: 5.0,
                    rise: 2.0,
                },
                Motion::Turn {
                    point: [-3.0, 0.0, 0.0],
                    axis: [0.6, 0.0, 0.8],
                    angle: 4.0,
                },
            ],
        }
        .checked()
        .unwrap();
        let p = [0.5, 1.0, -1.0];
        for radius in [0.0, 1.5] {
            for (t0, t1) in [(0.0, 1.0), (0.2, 0.3), (0.7, 0.701)] {
                let of = moves.bounds(p, radius, t0, t1);
                let ds = moves.derivatives(p, radius, t0, t1);
                assert_eq!([of.speed, of.acceleration], [ds[0], ds[1]]);
                let mut most = [0.0f64; 4];
                for k in 0..=40 {
                    let t = t0 + (t1 - t0) * f64::from(k) / 40.0;
                    for a in 0..12 {
                        let a = f64::from(a) * 0.55;
                        let d = [det::cos(a) * 0.6, det::sin(a), det::cos(a) * 0.8];
                        let q = add(p, mul(d, radius));
                        let h = 1e-3;
                        // central differences at five places, each good to some h² of itself
                        let x = |j: i32| moves.at(q, t + h * f64::from(j));
                        let sum = |w: [f64; 5]| {
                            (-2..=2)
                                .zip(w)
                                .fold([0.0; 3], |s, (j, w)| add(s, mul(x(j), w)))
                        };
                        for (m, (w, by)) in most.iter_mut().zip([
                            ([0.0, -0.5, 0.0, 0.5, 0.0], h),
                            ([0.0, 1.0, -2.0, 1.0, 0.0], h * h),
                            ([-0.5, 1.0, 0.0, -1.0, 0.5], h * h * h),
                            ([1.0, -4.0, 6.0, -4.0, 1.0], h * h * h * h),
                        ]) {
                            *m = m.max(norm(sum(w)) / by);
                        }
                    }
                }
                for (m, d) in most.iter().zip(ds) {
                    assert!(*m <= d * (1.0 + 1e-3), "{most:?} {ds:?}");
                }
                assert!((of.turn - 18.0).abs() <= 1e-12);
            }
        }
    }

    /// A point turned 128 whole turns, 0.2 from the axis, while slid 25 along it or
    /// square to it: a tight curl.
    /// Every 1/128 of the motion it is back on a straight line, which a path judged by points
    /// at even fractions once took for the whole of it. At every instant the fit is within its
    /// tolerance of the point.
    #[test]
    fn a_tight_curl_is_not_taken_for_a_line() {
        for by in [[0.0, 0.0, 25.0], [25.0, 0.0, 0.0]] {
            let moves = Moves {
                steps: vec![
                    Motion::Turn {
                        point: [0.0; 3],
                        axis: [0.0, 0.0, 1.0],
                        angle: 256.0 * core::f64::consts::PI,
                    },
                    Motion::Slide { by },
                ],
            };
            let (curve, error) = path(&moves, [0.2, 0.0, 0.0], 1e-6).unwrap();
            assert!(error <= 1e-6, "{error}");
            let Curve::Spline { knots, points } = &curve else {
                panic!("a spline");
            };
            for k in 0..=20_011 {
                let t = f64::from(k) / 20_011.0;
                let q = super::super::traced::spline_at(knots, points, t).unwrap();
                let off = norm(sub(q, moves.at([0.2, 0.0, 0.0], t)));
                assert!(off <= error + 1e-12, "{t}: {off} {error}");
            }
        }
    }

    /// Two whole turns bring a point back to where it was at the start, the middle and the end:
    /// it is moved all the same. One on the axis is not.
    #[test]
    fn two_whole_turns_move_a_point_off_the_axis_only() {
        let moves = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: 4.0 * core::f64::consts::PI,
            }],
        };
        assert!(path(&moves, [3.0, 0.0, 0.0], 1e-7).is_ok());
        assert_eq!(
            path(&moves, [0.0, 0.0, 2.0], 1e-7).err(),
            Some(Refusal::Motion)
        );
    }

    /// A point turned half a turn about z while slid 25 along x (brep-bench
    /// swept/ball-turned-while-slid's centre): a curtate trochoid, fitted within its tolerance,
    /// its ends exact, and its length the bench's `∫₀¹ √(625 − 250π sin πt + 25π²) dt`.
    #[test]
    fn a_rolling_point_s_path_fits_its_trochoid() {
        let moves = Moves {
            steps: vec![
                Motion::Turn {
                    point: [0.0; 3],
                    axis: [0.0, 0.0, 1.0],
                    angle: core::f64::consts::PI,
                },
                Motion::Slide {
                    by: [25.0, 0.0, 0.0],
                },
            ],
        };
        let (curve, error) = path(&moves, [5.0, 0.0, 0.0], 1e-7).unwrap();
        assert!(error <= 1e-7, "{error}");
        let Curve::Spline { knots, points } = &curve else {
            panic!("a spline");
        };
        let first = points[0];
        let last = points[points.len() - 1];
        assert!(norm(sub(first, [5.0, 0.0, 0.0])) <= 1e-12, "{first:?}");
        assert!(norm(sub(last, [20.0, 0.0, 0.0])) <= 1e-9, "{last:?}");
        // its length by dense chords
        let (a, b) = (knots[0], knots[knots.len() - 1]);
        let mut length = 0.0;
        let mut prev = first;
        for i in 1..=200_000 {
            let s = a + (b - a) * f64::from(i) / 200_000.0;
            let q = super::super::traced::spline_at(knots, points, s).unwrap();
            length += norm(sub(q, prev));
            prev = q;
        }
        assert!((length - 18.187_140_112_880_417).abs() <= 1e-6, "{length}");
    }

    /// The rolling point's moves with the turn's axis given at length 2: checked, the axis is
    /// unit, so (5, 0, 0) is half turned (a quarter turn) and half slid at t = 0.5, (12.5, 5, 0),
    /// not turned twice as far; and the path is the unit axis's, point for point.
    #[test]
    fn an_axis_of_any_length_turns_as_its_unit_axis() {
        let rolling = |axis: V| Moves {
            steps: vec![
                Motion::Turn {
                    point: [0.0; 3],
                    axis,
                    angle: core::f64::consts::PI,
                },
                Motion::Slide {
                    by: [25.0, 0.0, 0.0],
                },
            ],
        };
        let long = rolling([0.0, 0.0, 2.0]).checked().unwrap();
        let q = long.at([5.0, 0.0, 0.0], 0.5);
        assert!(norm(sub(q, [12.5, 5.0, 0.0])) <= 1e-12, "{q:?}");
        let unit_moves = rolling([0.0, 0.0, 1.0]).checked().unwrap();
        assert_eq!(long, unit_moves);
        let (a, _) = path(&rolling([0.0, 0.0, 2.0]), [5.0, 0.0, 0.0], 1e-7).unwrap();
        let (b, _) = path(&rolling([0.0, 0.0, 1.0]), [5.0, 0.0, 0.0], 1e-7).unwrap();
        assert_eq!(a, b);
        // the tolerance is taken of the checked moves: only they are a rigid motion
        let (long_rigid, unit_rigid) = (
            rolling([0.0, 0.0, 2.0]).rigid().unwrap(),
            rolling([0.0, 0.0, 1.0]).rigid().unwrap(),
        );
        assert_eq!(
            tolerance(&long_rigid, [5.0, 0.0, 0.0], 1.0),
            tolerance(&unit_rigid, [5.0, 0.0, 0.0], 1.0)
        );
    }

    /// Unchecked moves with an axis of length 2: `at` takes the axis at unit length, as
    /// `at_with_velocity` does, so the two agree, and with the checked moves.
    #[test]
    fn unchecked_moves_go_where_checked_ones_do() {
        let moves = Moves {
            steps: vec![
                Motion::Turn {
                    point: [1.0, 2.0, 0.0],
                    axis: [0.0, 0.0, 2.0],
                    angle: 2.5,
                },
                Motion::Screw {
                    point: [0.0, -1.0, 0.0],
                    axis: [0.0, 0.0, -3.0],
                    angle: 1.25,
                    rise: 0.75,
                },
                Motion::Slide {
                    by: [4.0, -1.0, 0.5],
                },
            ],
        };
        let checked = moves.checked().unwrap();
        let p = [5.0, 0.5, -2.0];
        for t in [0.0, 0.3, 0.5, 0.9, 1.0] {
            let q = moves.at(p, t);
            assert!(norm(sub(q, checked.at(p, t))) <= 1e-12, "{t}");
            let (qv, _) = moves.at_with_velocity(p, t);
            assert!(norm(sub(qv, q)) <= 1e-12, "{t}");
        }
    }

    /// A quarter circle as a rational quadratic, its middle control point at the corner.
    fn quarter(knots: &[f64]) -> Result<Framed, Refusal> {
        let w = core::f64::consts::FRAC_1_SQRT_2;
        Framed::new(
            2,
            knots,
            &[
                [10.0, 0.0, 0.0, 1.0],
                [10.0, 10.0, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
            [0.0, 0.0, 1.0],
        )
    }

    /// Knots that decrease are refused, not evaluated.
    #[test]
    fn decreasing_knots_are_refused() {
        assert!(quarter(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).is_ok());
        assert_eq!(
            quarter(&[0.0, 0.5, 0.0, 1.0, 1.0, 1.0]).err(),
            Some(Refusal::Path)
        );
        assert_eq!(
            quarter(&[0.0, 0.0, 0.0, 1.0, 1.0, 0.5]).err(),
            Some(Refusal::Path)
        );
    }

    /// A cubic whose tangent vanishes at a cusp between the samples (at `u = 0.5 + 1/3000`,
    /// no multiple of 1/1024) is refused: the frame would turn half a turn there at once.
    /// The same curve with its cusp smoothed away is carried.
    #[test]
    fn a_tangent_that_vanishes_between_samples_is_refused() {
        // c(u) = (s³, s², 0), s = u − u₀, c′(u₀) = 0: a cusp at u₀
        let u0 = 0.5 + 1.0 / 3000.0;
        // the power form on [0, 1] as Bézier control points: c(u) = Σ B_k(u) P_k
        let bezier = |c: [[f64; 4]; 2]| -> Vec<[f64; 4]> {
            // each coordinate a cubic a + b u + c u² + d u³ in Bézier form
            let cp = |[a, b, c2, d]: [f64; 4]| {
                [a, a + b / 3.0, a + 2.0 * b / 3.0 + c2 / 3.0, a + b + c2 + d]
            };
            let (x, y) = (cp(c[0]), cp(c[1]));
            (0..4).map(|k| [x[k], y[k], 0.0, 1.0]).collect()
        };
        // s³ = −u₀³ + 3u₀² u − 3u₀ u² + u³, s² = u₀² − 2u₀ u + u²
        let cusp = bezier([
            [-u0 * u0 * u0, 3.0 * u0 * u0, -3.0 * u0, 1.0],
            [u0 * u0, -2.0 * u0, 1.0, 0.0],
        ]);
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        assert_eq!(
            Framed::new(3, &knots, &cusp, [0.0, 0.0, 1.0]).err(),
            Some(Refusal::PathStops)
        );
        // (s³ + s/10, s², 0): its tangent (3s² + 1/10, 2s, 0) never vanishes
        let smooth = bezier([
            [
                -u0 * u0 * u0 - u0 / 10.0,
                3.0 * u0 * u0 + 0.1,
                -3.0 * u0,
                1.0,
            ],
            [u0 * u0, -2.0 * u0, 1.0, 0.0],
        ]);
        assert!(Framed::new(3, &knots, &smooth, [0.0, 0.0, 1.0]).is_ok());
    }

    /// Four quarter arcs of a circle of `radius` from the origin, x their first tangent, after a
    /// line of 2 and before one of `run`: degree 2, its knots by length.
    pub(crate) fn line_loop_line(radius: f64, run: f64) -> (Vec<f64>, Vec<[f64; 4]>) {
        let w = det::sqrt(0.5);
        let line = |a: f64, b: f64| [[0.5 * (a + b), 0.0, 0.0, 1.0], [b, 0.0, 0.0, 1.0]];
        let mut points = vec![[-2.0, 0.0, 0.0, 1.0]];
        points.extend(line(-2.0, 0.0));
        for [x, y, k] in [
            [1.0, 0.0, w],
            [1.0, 1.0, 1.0],
            [1.0, 2.0, w],
            [0.0, 2.0, 1.0],
            [-1.0, 2.0, w],
            [-1.0, 1.0, 1.0],
            [-1.0, 0.0, w],
            [0.0, 0.0, 1.0],
        ] {
            points.push([x * radius, y * radius, 0.0, k]);
        }
        points.extend(line(0.0, run));
        let quarter = 0.5 * core::f64::consts::PI * radius;
        let mut at = 0.0;
        let mut knots = vec![0.0; 3];
        for l in [2.0, quarter, quarter, quarter, quarter, run] {
            at += l;
            knots.extend([at, at]);
        }
        knots.push(at);
        (knots, points)
    }

    /// A frame's bounds hold over any stretch of its intervals, for points anywhere within the
    /// radius: the speed as given, the acceleration by differences of it. Along lines, arcs
    /// (one a thousandth of the path long) and a cubic with uneven weights; and over a short
    /// stretch they are close to what is there, not just over it.
    #[test]
    fn a_frame_s_bounds_hold_over_the_stretch() {
        let mut frames: Vec<Framed> = [(0.05, 400.0), (3.0, 2.0)]
            .iter()
            .map(|&(radius, run)| {
                let (knots, points) = line_loop_line(radius, run);
                Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap()
            })
            .collect();
        frames.push(
            Framed::new(
                3,
                &[0.0, 0.0, 0.0, 0.0, 0.3, 1.0, 1.0, 1.0, 1.0],
                &[
                    [100.0, 0.0, 5.0, 1.0],
                    [103.0, 4.0, 5.0, 0.4],
                    [108.0, 5.0, 5.0, 2.5],
                    [111.0, -2.0, 5.0, 0.7],
                    [118.0, 1.0, 5.0, 1.5],
                ],
                [0.0, 0.0, 1.0],
            )
            .unwrap(),
        );
        for f in &frames {
            let grid = f.intervals().unwrap();
            let p = add(f.start, [0.4, -0.7, 0.0]);
            for w in grid.windows(2) {
                for (from, part) in [(0.0, 1.0), (0.25, 0.5), (0.4, 0.01)] {
                    let t0 = w[0] + (w[1] - w[0]) * from;
                    let t1 = t0 + (w[1] - w[0]) * part;
                    for radius in [0.0, 0.3] {
                        let of = f.bounds(p, radius, t0, t1);
                        let mut most = [0.0f64; 2];
                        for k in 1..20 {
                            let t = t0 + (t1 - t0) * f64::from(k) / 20.0;
                            let h = 1e-3 * (t1 - t0);
                            for a in 0..6 {
                                let a = f64::from(a) * 1.1;
                                let q = add(p, [radius * det::cos(a), radius * det::sin(a), 0.0]);
                                let v = |t: f64| f.at_with_velocity(q, t).1;
                                most[0] = most[0].max(norm(v(t)));
                                let change = norm(sub(v(t + h), v(t - h))) / (2.0 * h);
                                most[1] = most[1].max(change);
                            }
                        }
                        assert!(most[0] <= of.speed * (1.0 + 1e-6), "{most:?} {of:?}");
                        let rounding = 1e-9 * of.speed / (t1 - t0);
                        assert!(
                            most[1] <= of.acceleration * (1.0 + 1e-3) + rounding,
                            "{most:?} {of:?}"
                        );
                        if part < 0.1 && radius == 0.0 {
                            assert!(of.speed <= 1.1 * most[0], "{most:?} {of:?}");
                        }
                    }
                }
            }
        }
    }

    /// Between two of a frame's intervals its tangent turns through at most 15°, however short
    /// the stretch it turns in: here a whole turn in a 13 000th of the path, between two of
    /// 1024 even samples, which saw no turn at all. Each quarter arc needs six.
    #[test]
    fn a_frame_s_intervals_bound_its_turn_in_a_short_loop() {
        for (radius, run) in [(0.05, 4000.0), (0.01, 1000.0), (0.02, 1000.0), (3.0, 2.0)] {
            let (knots, points) = line_loop_line(radius, run);
            let f = Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).unwrap();
            let grid = f.intervals().unwrap();
            assert_eq!((grid[0], grid[grid.len() - 1]), (0.0, 1.0));
            assert_eq!(f.breaks().len(), 5);
            assert!(f.breaks().iter().all(|b| grid.contains(b)));
            let mut whole = 0.0;
            for w in grid.windows(2) {
                let end = w[1] - 1e-9 * (w[1] - w[0]);
                let (a, b) = (f.frame(w[0]).unwrap().1, f.frame(end).unwrap().1);
                let (a, b) = (unit(a).unwrap(), unit(b).unwrap());
                let turned = det::asin(dot(cross(a, b), f.up));
                assert!(turned.abs() <= TURN_PER_INTERVAL + 1e-9, "{turned}");
                assert!(dot(a, b) > 0.9);
                whole += turned;
            }
            let round = 2.0 * core::f64::consts::PI;
            assert!((whole - round).abs() <= 1e-6, "{radius}: {whole}");
        }
    }

    /// A path with a corner (two lines square to each other) would make its frame jump: refused.
    /// One whose lines run on is not.
    #[test]
    fn a_path_with_a_corner_is_refused() {
        let knots = [0.0, 0.0, 0.5, 1.0, 1.0];
        let to = |end: [f64; 4]| {
            let points = [[0.0, 0.0, 0.0, 1.0], [5.0, 0.0, 0.0, 1.0], end];
            Framed::new(1, &knots, &points, [0.0, 0.0, 1.0]).err()
        };
        assert_eq!(to([5.0, 5.0, 0.0, 1.0]), Some(Refusal::PathCorner));
        assert_eq!(to([5.0, 1e-3, 0.0, 1.0]), Some(Refusal::PathCorner));
        assert_eq!(to([0.0, 0.0, 0.0, 1.0]), Some(Refusal::PathCorner));
        assert_eq!(to([9.0, 0.0, 0.0, 1.0]), None);
        // a gap: the knot between taken more often than the degree
        let points =
            [[0.0, 1.0], [5.0, 1.0], [6.0, 1.0], [9.0, 1.0]].map(|[x, w]| [x, 0.0, 0.0, w]);
        let knots = [0.0, 0.0, 0.5, 0.5, 1.0, 1.0];
        assert_eq!(
            Framed::new(1, &knots, &points, [0.0, 0.0, 1.0]).err(),
            Some(Refusal::PathCorner)
        );
    }

    /// A path that climbs out of the plane square to `up`, and one that turns too far, are refused
    /// as that.
    #[test]
    fn a_path_out_of_the_plane_or_winding_too_far_is_refused_as_that() {
        let knots = [0.0, 0.0, 1.0, 1.0];
        let climbs = [[0.0, 0.0, 0.0, 1.0], [10.0, 0.0, 5.0, 1.0]];
        assert_eq!(
            Framed::new(1, &knots, &climbs, [0.0, 0.0, 1.0]).err(),
            Some(Refusal::PathOutOfPlane)
        );
        // a hundred and eighty turns, a quarter to a span
        let n = 720_usize;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let ring = [
            [1.0, 0.0, 1.0],
            [1.0, 1.0, w],
            [0.0, 1.0, 1.0],
            [-1.0, 1.0, w],
            [-1.0, 0.0, 1.0],
            [-1.0, -1.0, w],
            [0.0, -1.0, 1.0],
            [1.0, -1.0, w],
        ];
        let points: Vec<[f64; 4]> = (0..=2 * n)
            .map(|k| ring[k % 8])
            .map(|[x, y, w]| [x, y, 0.0, w])
            .collect();
        let mut knots = vec![0.0; 3];
        for k in 1..n {
            knots.extend([k as f64; 2]);
        }
        knots.extend([n as f64; 3]);
        assert_eq!(
            Framed::new(2, &knots, &points, [0.0, 0.0, 1.0]).err(),
            Some(Refusal::TurnsTooMuch)
        );
    }

    /// A screw's axis is made unit too, so its rise is along the unit axis.
    #[test]
    fn a_screw_s_axis_of_any_length_rises_as_its_unit_axis() {
        let screw = |axis: V| Moves {
            steps: vec![Motion::Screw {
                point: [0.0; 3],
                axis,
                angle: core::f64::consts::PI,
                rise: 3.0,
            }],
        };
        let long = screw([0.0, 0.0, 5.0]).checked().unwrap();
        assert_eq!(long, screw([0.0, 0.0, 1.0]).checked().unwrap());
    }

    /// An axis of no length, or not finite, is refused, as is a number not finite.
    #[test]
    fn an_axis_of_no_length_or_not_finite_is_refused() {
        for axis in [[0.0; 3], [f64::NAN, 0.0, 1.0], [0.0, f64::INFINITY, 1.0]] {
            let turn = Moves {
                steps: vec![Motion::Turn {
                    point: [0.0; 3],
                    axis,
                    angle: 1.0,
                }],
            };
            assert_eq!(turn.checked(), Err(Refusal::Motion), "{axis:?}");
            let screw = Moves {
                steps: vec![Motion::Screw {
                    point: [0.0; 3],
                    axis,
                    angle: 1.0,
                    rise: 1.0,
                }],
            };
            assert_eq!(screw.checked(), Err(Refusal::Motion), "{axis:?}");
        }
        let nan_angle = Moves {
            steps: vec![Motion::Turn {
                point: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                angle: f64::NAN,
            }],
        };
        assert_eq!(nan_angle.checked(), Err(Refusal::Motion));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
