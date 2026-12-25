
    use super::*;
    use crate::math::det;
    use crate::math::{PI, TWO_PI};

    fn sample(at: Point3, feet: &[(Point3, Vec3)]) -> Sample {
        Sample {
            at,
            feet: feet.to_vec(),
        }
    }

    #[test]
    fn the_direction_is_the_mean_normal_at_the_nearest_feet() {
        // On a cylinder of radius 29 about y at z = -21: normals tilt ±θ about y either side.
        let n = |x: f64| Vec3::new(x / 29.0, 0.0, (29.0_f64 * 29.0 - x * x).sqrt() / 29.0);
        let s: Vec<Sample> = [-20.0, 0.0, 20.0]
            .iter()
            .map(|x| sample(Vec3::new(*x, 0.0, 0.0), &[(Vec3::new(*x, 0.0, 0.0), n(*x))]))
            .collect();
        let d = sweep_direction(&s, None).unwrap();
        assert!((d - Vec3::Z).length() < 1e-15, "{d:?}");
        // Of two faces, the nearer foot decides.
        let two = [sample(
            Vec3::ZERO,
            &[
                (Vec3::new(0.0, 0.0, 5.0), Vec3::X),
                (Vec3::new(0.0, 0.0, 1.0), Vec3::Y * 3.0),
            ],
        )];
        assert_eq!(sweep_direction(&two, None).unwrap(), Vec3::Y);
        // A given direction is unitized.
        assert_eq!(
            sweep_direction(&s, Some(Vec3::new(0.0, 0.0, -4.0))).unwrap(),
            -Vec3::Z
        );
    }

    #[test]
    fn a_sweep_along_the_face_everywhere_is_refused() {
        let flat: Vec<Sample> = (0..5)
            .map(|i| {
                sample(
                    Vec3::new(f64::from(i), 0.0, 0.0),
                    &[(Vec3::new(f64::from(i), 0.0, 0.0), Vec3::Z)],
                )
            })
            .collect();
        assert_eq!(
            sweep_direction(&flat, Some(Vec3::Y)),
            Err(SweepRefusal::AlongFace)
        );
        // Tilted half a degree off the face still runs along it; two degrees cuts across.
        let tilt =
            |deg: f64| Vec3::new(0.0, det::cos(deg.to_radians()), det::sin(deg.to_radians()));
        assert_eq!(
            sweep_direction(&flat, Some(tilt(0.5))),
            Err(SweepRefusal::AlongFace)
        );
        assert!(sweep_direction(&flat, Some(tilt(2.0))).is_ok());
        assert_eq!(
            sweep_direction(&flat, Some(Vec3::ZERO)),
            Err(SweepRefusal::NoDirection)
        );
        assert_eq!(
            sweep_direction(&flat, Some(Vec3::new(f64::NAN, 0.0, 1.0))),
            Err(SweepRefusal::NoDirection)
        );
        assert_eq!(
            sweep_direction(&[sample(Vec3::ZERO, &[])], None),
            Err(SweepRefusal::NoFace)
        );
        // With no face under the curve a given direction stands.
        assert_eq!(
            sweep_direction(&[sample(Vec3::ZERO, &[])], Some(Vec3::Y * 2.0)),
            Ok(Vec3::Y)
        );
        // Normals that cancel out give no direction.
        let both = [
            sample(Vec3::ZERO, &[(Vec3::ZERO, Vec3::Z)]),
            sample(Vec3::X, &[(Vec3::X, -Vec3::Z)]),
        ];
        assert_eq!(sweep_direction(&both, None), Err(SweepRefusal::NoDirection));
    }

    #[test]
    fn the_cutoff_is_where_a_crossing_moves_57_times_an_error() {
        // 1 / sin 1° = 57.30: an error e square to the face moves the crossing by e / sin(angle).
        assert!((1.0 / ALONG_FACE - 57.298_688_498_550_18).abs() < 1e-9);
        assert!((ALONG_FACE - det::sin(1.0_f64.to_radians())).abs() < 1e-17);
        let flat = [sample(Vec3::ZERO, &[(Vec3::ZERO, Vec3::Z)])];
        let tilt =
            |deg: f64| Vec3::new(0.0, det::cos(deg.to_radians()), det::sin(deg.to_radians()));
        assert_eq!(
            sweep_direction(&flat, Some(tilt(0.99))),
            Err(SweepRefusal::AlongFace)
        );
        assert!(sweep_direction(&flat, Some(tilt(1.01))).is_ok());
    }

    #[test]
    fn a_line_sweeps_to_a_plane_strip_on_its_left() {
        let s = line_strip(Vec3::new(1.0, 2.0, 0.0), Vec3::new(1.0, 12.0, 0.0), Vec3::Z).unwrap();
        assert_eq!(
            (s.origin, s.u, s.v, s.length),
            (Vec3::new(1.0, 2.0, 0.0), Vec3::Z, Vec3::Y, 10.0)
        );
        // u × v = z × y = -x: the left of a line running +y, seen from +z.
        assert_eq!(s.u.cross(s.v), -Vec3::X);
        // A line slanting along the sweep: v square to it, the line's run across the sweep.
        let slant = line_strip(Vec3::ZERO, Vec3::new(10.0, 0.0, 10.0), Vec3::Z).unwrap();
        assert_eq!((slant.v, slant.length), (Vec3::X, 10.0));
        assert!(line_strip(Vec3::ZERO, Vec3::Z * 3.0, Vec3::Z).is_none());
        assert!(line_strip(Vec3::ZERO, Vec3::ZERO, Vec3::Z).is_none());
    }

    #[test]
    fn an_arc_about_the_sweep_is_a_cylinder_strip() {
        // A quarter turn of radius 5 about +z from (5, 0, 0).
        let a = arc_strip(
            Vec3::new(5.0, 0.0, 2.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::Z,
            HALF_PI,
            Vec3::Z,
        )
        .unwrap();
        assert_eq!(
            (a.x, a.y, a.radius, a.angles),
            (Vec3::X, Vec3::Y, 5.0, [0.0, HALF_PI])
        );
        assert!(
            a.left_inside,
            "counter-clockwise seen from the sweep: the left is inside"
        );
        assert!(
            !arc_strip(
                Vec3::new(5.0, 0.0, 2.0),
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::Z,
                HALF_PI,
                -Vec3::Z
            )
            .unwrap()
            .left_inside
        );
        assert!(
            !arc_strip(
                Vec3::new(5.0, 0.0, 2.0),
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::Z,
                -HALF_PI,
                Vec3::Z
            )
            .unwrap()
            .left_inside
        );
        assert!(arc_strip(
            Vec3::new(5.0, 0.0, 2.0),
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::Z,
            HALF_PI,
            Vec3::X
        )
        .is_none());
        assert!(arc_strip(Vec3::ZERO, Vec3::ZERO, Vec3::Z, HALF_PI, Vec3::Z).is_none());
    }

    #[test]
    fn only_an_exactly_parallel_axis_gets_a_cylinder() {
        let (start, center) = (Vec3::new(5.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 2.0));
        // Exactly along the sweep, at any length or either way: the exact cylinder.
        for axis in [Vec3::Z * 3.0, -Vec3::Z] {
            let a = arc_strip(start, center, axis, HALF_PI, Vec3::Z).unwrap();
            assert_eq!((a.origin, a.radius), (center, 5.0));
        }
        // An axis 1e-12 off the sweep: a cylinder about it would drift 1e-12 · t from the sheet at
        // sweep distance t, so none is given and the arc's rational pieces are translated along
        // the sweep itself, every control point moving exactly along z.
        let tilted = Vec3::new(1e-12, 0.0, 1.0);
        assert!(arc_strip(start, center, tilted, HALF_PI, Vec3::Z).is_none());
        let pieces = arc_beziers(start, center, tilted, HALF_PI).unwrap();
        assert_eq!(pieces.len(), 1);
        // The piece is the parallel case's quarter circle (radius 5 about (0, 0, 2), from
        // (5, 0, 2) to (0, 5, 2)) to within the tilt times the radius.
        let point = |q: [f64; 4]| Vec3::new(q[0] / q[3], q[1] / q[3], q[2] / q[3]);
        assert!(point(pieces[0][0]).distance(start) < 1e-12);
        assert!(point(pieces[0][2]).distance(Vec3::new(0.0, 5.0, 2.0)) < 1e-10);
        let [lo, hi] = extruded_rows(
            &pieces[0],
            Vec3::Z,
            Vec3::new(-1.0, -1.0, -100.0),
            Vec3::new(6.0, 6.0, 100.0),
        )
        .unwrap();
        for ((l, h), q) in lo.iter().zip(&hi).zip(&pieces[0]) {
            // The sheet's section is the arc itself: x, y and the weight of each control point
            // are the piece's (to rounding of the divide and multiply by the weight).
            let (pl, pq) = (point(*l), point(*q));
            assert!((pl.x - pq.x).abs() < 1e-12 && (pl.y - pq.y).abs() < 1e-12);
            assert_eq!(l[3], q[3]);
            assert_eq!(
                (l[0], l[1], l[3]),
                (h[0], h[1], h[3]),
                "moved off the sweep"
            );
            assert!(h[2] / h[3] - l[2] / l[3] >= 200.0, "spans the box along z");
        }
    }

    #[test]
    fn an_arc_is_quarter_turn_rational_quadratics_on_its_circle() {
        let (c, r) = (Vec3::new(1.0, 2.0, 3.0), 4.0);
        let k = Vec3::new(0.0, 1.0, 1.0);
        let start = c + Vec3::X * r;
        let pieces = arc_beziers(start, c, k, 1.5 * PI).unwrap();
        assert_eq!(pieces.len(), 3);
        let point = |p: &[[f64; 4]; 3], t: f64| {
            let b = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
            let h = (0..4)
                .map(|i| p.iter().zip(&b).map(|(q, b)| q[i] * b).sum::<f64>())
                .collect::<Vec<_>>();
            Vec3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3])
        };
        let ku = k.unitize().unwrap();
        for p in &pieces {
            for t in [0.0, 0.3, 0.5, 0.9, 1.0] {
                let q = point(p, t);
                assert!((q.distance(c) - r).abs() < 1e-12, "off the circle at {t}");
                assert!((q - c).dot(ku).abs() < 1e-12, "off the arc's plane");
            }
        }
        // Ends: the start, then three quarter turns on about k (right hand).
        let end = point(pieces.last().unwrap(), 1.0);
        let want = c + (Vec3::X * det::cos(1.5 * PI) + ku.cross(Vec3::X) * det::sin(1.5 * PI)) * r;
        assert!(end.distance(want) < 1e-12);
        assert!(point(&pieces[0], 0.0).distance(start) < 1e-12);
        assert!(arc_beziers(start, c, k, TWO_PI + 0.1).is_none());
        assert!(arc_beziers(start, c, k, 0.0).is_none());
    }

    #[test]
    fn a_span_bounds_the_extruded_rows_where_the_box_reaches_further() {
        let ctrl = [[0.0, 0.0, 1.0, 1.0], [10.0, 0.0, 2.0, 1.0]];
        let (min, max) = (Vec3::new(-1.0, -1.0, -50.0), Vec3::new(11.0, 1.0, 50.0));
        let within = |span| extruded_rows_within(&ctrl, Vec3::Z, min, max, span);
        // Each control point 3 below and 4 above itself, the slant of the line kept.
        let [lo, hi] = within([-3.0, 4.0]).unwrap();
        assert_eq!(lo, vec![[0.0, 0.0, -2.0, 1.0], [10.0, 0.0, -1.0, 1.0]]);
        assert_eq!(hi, vec![[0.0, 0.0, 5.0, 1.0], [10.0, 0.0, 6.0, 1.0]]);
        // Open above: the box's top, 50 - 1 over the lowest point.
        let [lo, hi] = within([-3.0, f64::INFINITY]).unwrap();
        assert_eq!((lo[0][2], hi[0][2]), (-2.0, 50.0));
        assert!(within([4.0, 4.0]).is_none());
    }

    #[test]
    fn a_curve_on_the_faces_spans_half_way_to_where_its_sweep_meets_them_again() {
        // On the front of a cylinder of radius 40, swept square to its axis: at 0 and 15 across,
        // the far side is 2 sqrt(40² - x²) behind and nothing is ahead.
        let at = |x: f64| Crossing {
            off: 0.0,
            slant: (1600.0 - x * x).sqrt() / 40.0,
            ahead: vec![],
            behind: vec![0.0, 2.0 * (1600.0 - x * x).sqrt()],
        };
        let far = (1600.0_f64 - 225.0).sqrt();
        let span = span_on_faces(&[at(0.0), at(15.0)], 0.01).unwrap();
        assert_eq!(span, [-far, f64::INFINITY]);
        // Nothing else met, off the faces, along them, or the next place too near: no span.
        let only = |c: Crossing| span_on_faces(&[c], 0.01);
        assert_eq!(
            only(Crossing {
                behind: vec![0.0],
                ..at(0.0)
            }),
            None
        );
        assert_eq!(
            only(Crossing {
                off: 0.02,
                ..at(0.0)
            }),
            None
        );
        assert_eq!(
            only(Crossing {
                slant: 0.01,
                ..at(0.0)
            }),
            None
        );
        assert_eq!(
            only(Crossing {
                off: 0.01,
                behind: vec![0.05],
                ..at(0.0)
            }),
            None
        );
        assert_eq!(span_on_faces(&[], 0.01), None);
    }

    #[test]
    fn a_span_runs_along_the_cylinders_axis_and_ends_the_sheet() {
        let span = [-3.0, 4.0];
        assert_eq!(span_on_axis(Vec3::X, Vec3::Y, Vec3::Z, span), span);
        // The axis against the sweep: the same heights told from the other end.
        assert_eq!(span_on_axis(Vec3::Y, Vec3::X, Vec3::Z, span), [-4.0, 3.0]);
        assert_eq!(slant(Vec3::Z, Vec3::new(0.0, 0.6, -0.8)), 0.8);
        // Heights are over the curve's nearest point: 10 up at x = 0, 20 up at x = 5.
        let curve = [Vec3::new(0.0, 0.0, 10.0), Vec3::new(5.0, 0.0, 20.0)];
        let past = |x: f64, z: f64| past_span(&curve, Vec3::Z, span, Vec3::new(x, 0.0, z));
        assert!(!past(1.0, 13.0) && past(1.0, 15.0) && past(1.0, 6.0));
        assert!(!past(4.0, 23.0) && past(4.0, 13.0));
        assert!(!past_span(&[], Vec3::Z, span, Vec3::X));
    }

    #[test]
    fn a_bezier_extrudes_past_the_box() {
        let ctrl = [
            [0.0, 0.0, 0.0, 1.0],
            [5.0, 10.0, 0.0, 1.0],
            [10.0, 0.0, 0.0, 1.0],
        ];
        let [lo, hi] = extruded_rows(
            &ctrl,
            Vec3::Z,
            Vec3::new(-1.0, -1.0, -3.0),
            Vec3::new(11.0, 11.0, 7.0),
        )
        .unwrap();
        assert_eq!(
            lo,
            vec![
                [0.0, 0.0, -3.0, 1.0],
                [5.0, 10.0, -3.0, 1.0],
                [10.0, 0.0, -3.0, 1.0]
            ]
        );
        assert_eq!(
            hi,
            vec![
                [0.0, 0.0, 7.0, 1.0],
                [5.0, 10.0, 7.0, 1.0],
                [10.0, 0.0, 7.0, 1.0]
            ]
        );
        // Weights stay with their points.
        let rational = [
            [0.0, 0.0, 0.0, 1.0],
            [2.5, 0.0, 0.0, 0.5],
            [10.0, 0.0, 0.0, 1.0],
        ];
        let [lo, _] = extruded_rows(
            &rational,
            Vec3::Y,
            Vec3::new(0.0, -2.0, 0.0),
            Vec3::new(10.0, 2.0, 0.0),
        )
        .unwrap();
        assert_eq!(lo[1], [2.5, -1.0, 0.0, 0.5]);
        // A straight curve along the sweep has no sheet.
        assert!(extruded_rows(
            &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 4.0, 1.0]],
            Vec3::Z,
            Vec3::ZERO,
            Vec3::Z
        )
        .is_none());
        assert!(extruded_rows(
            &[[0.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0]],
            Vec3::Z,
            Vec3::ZERO,
            Vec3::Z
        )
        .is_none());
    }

    #[test]
    fn ends_closes_and_turns() {
        assert_eq!(
            reach_past(
                Vec3::ZERO,
                Vec3::new(3.0, 4.0, 0.0),
                Vec3::new(1.5, 2.0, 0.0)
            ),
            5.0
        );
        assert_eq!(
            run_on(Vec3::X, Vec3::Y * 2.0, -3.0),
            Some(Vec3::new(1.0, -3.0, 0.0))
        );
        // Square to the sweep: `far` itself. At 45° to it: far / sin 45° = 2√2 along (1, 0, 1)/√2,
        // which is 2 across. Along the sweep: none.
        assert_eq!(
            run_on_across(Vec3::X, Vec3::Y * 2.0, Vec3::Z, -3.0),
            Some(Vec3::new(1.0, -3.0, 0.0))
        );
        let slant = run_on_across(Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0), Vec3::Z, 2.0).unwrap();
        assert!(
            slant.distance(Vec3::new(2.0, 0.0, 2.0)) < 1e-12,
            "{slant:?}"
        );
        assert_eq!(
            run_on_across(Vec3::ZERO, Vec3::Z, -Vec3::Z * 3.0, 2.0),
            None
        );
        assert!(closes(Vec3::X, Vec3::X) && !closes(Vec3::X, Vec3::Y));
        let square = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Y,
            Vec3::ZERO,
        ];
        assert_eq!(turn_about(&square, Vec3::Z), 1.0);
        assert_eq!(turn_about(&square, -Vec3::Z), -1.0);
    }

    #[test]
    fn a_loop_turns_one_way_unless_it_crosses_itself_or_has_no_area() {
        let square = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Y,
            Vec3::ZERO,
        ];
        assert_eq!(loop_turn(&square, Vec3::Z), Some(true));
        assert_eq!(loop_turn(&square, -Vec3::Z), Some(false));
        let reversed: Vec<Vec3> = square.iter().rev().copied().collect();
        assert_eq!(loop_turn(&reversed, Vec3::Z), Some(false));
        // A circle of radius 0.005 in 8 points either way round.
        let circle = |sign: f64| -> Vec<Vec3> {
            (0..=8)
                .map(|i| {
                    let t = sign * TWO_PI * f64::from(i) / 8.0;
                    Vec3::new(0.005 * det::cos(t), 0.005 * det::sin(t), 0.0)
                })
                .collect()
        };
        assert_eq!(loop_turn(&circle(1.0), Vec3::Z), Some(true));
        assert_eq!(loop_turn(&circle(-1.0), Vec3::Z), Some(false));
        // A chord there and back encloses nothing: not told, not clockwise.
        let chord = [Vec3::ZERO, Vec3::X * 0.01, Vec3::ZERO];
        assert_eq!(loop_turn(&chord, Vec3::Z), None);
        // (0,0,0), (4,4,0), (0,4,2), (4,0,2) seen along +z: a bow tie whose lobes enclose +8 and
        // -8 (the total turn is 0); either way, its lobes turn opposite ways.
        let bow = [
            Vec3::ZERO,
            Vec3::new(4.0, 4.0, 0.0),
            Vec3::new(0.0, 4.0, 2.0),
            Vec3::new(4.0, 0.0, 2.0),
            Vec3::ZERO,
        ];
        assert_eq!(turn_about(&bow, Vec3::Z), 0.0);
        assert_eq!(loop_turn(&bow, Vec3::Z), None);
        // Lobes of unequal size, (0,0), (4,4), (0,4), (6,0): the total turn (16 − 24) / 2 = -4
        // favours one lobe, and the view still crosses itself.
        let uneven = [
            Vec3::ZERO,
            Vec3::new(4.0, 4.0, 0.0),
            Vec3::new(0.0, 4.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::ZERO,
        ];
        assert_eq!(turn_about(&uneven, Vec3::Z), -4.0);
        assert_eq!(loop_turn(&uneven, Vec3::Z), None);
        // The same lobes with the crossing at a vertex, (2.4, 2.4) on the diagonal, which the
        // edge from (0, 4) to (6, 0) passes through: still a crossing.
        let through_vertex = [
            Vec3::ZERO,
            Vec3::new(2.4, 2.4, 0.0),
            Vec3::new(4.0, 4.0, 0.0),
            Vec3::new(0.0, 4.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::ZERO,
        ];
        assert_eq!(loop_turn(&through_vertex, Vec3::Z), None);
        // A repeated point is no touch: the square with a corner sampled twice still turns.
        let doubled = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::X,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Y,
            Vec3::ZERO,
        ];
        assert_eq!(loop_turn(&doubled, Vec3::Z), Some(true));
        assert_eq!(loop_turn(&square, Vec3::ZERO), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
