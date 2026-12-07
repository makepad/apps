
    use super::*;
    use crate::eval::{Frame, Surface};
    use crate::math::{det, Vec2, HALF_PI};
    use crate::nurbs::math::gamma;
    use crate::prism::profile::Loop2;
    use std::f64::consts::PI;

    fn std_frame() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    fn cyl(radius: f64) -> Surface {
        Surface::Cylinder {
            frame: std_frame(),
            radius,
        }
    }

    fn cone(radius_at_origin: f64, half_angle: f64) -> Surface {
        Surface::Cone {
            frame: std_frame(),
            radius_at_origin,
            half_angle,
        }
    }

    fn seg(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        }
    }

    /// The four straight pcurves of the parameter rectangle, in order.
    fn rect(u0: f64, u1: f64, v0: f64, v1: f64) -> Vec<Curve2> {
        vec![
            seg([u0, v0], [u1, v0]),
            seg([u1, v0], [u1, v1]),
            seg([u1, v1], [u0, v1]),
            seg([u0, v1], [u0, v0]),
        ]
    }

    fn line_of(e: &FlatEdge) -> (Vec2, Vec2) {
        match e {
            FlatEdge::Seg {
                seg: Seg2::Line { a, b },
                ..
            } => (*a, *b),
            other => panic!("not a line: {other:?}"),
        }
    }

    fn segs_of(edges: &[FlatEdge]) -> Vec<Seg2> {
        edges
            .iter()
            .map(|e| match e {
                FlatEdge::Seg { seg, .. } => *seg,
                FlatEdge::Curve { .. } | FlatEdge::Spans { .. } => panic!("not a segment"),
            })
            .collect()
    }

    /// The start and the end of a flat segment.
    fn ends(s: &Seg2) -> (Vec2, Vec2) {
        match *s {
            Seg2::Line { a, b } => (a, b),
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let (s0, c0) = det::sin_cos(start);
                let (s1, c1) = det::sin_cos(start + sweep);
                (
                    center + Vec2::new(c0, s0) * radius,
                    center + Vec2::new(c1, s1) * radius,
                )
            }
            ref other => panic!("not a line or an arc: {other:?}"),
        }
    }

    /// Each segment's end is the next one's start, within 1e-12 of their size.
    fn assert_closed(segs: &[Seg2]) {
        for (i, s) in segs.iter().enumerate() {
            let next = &segs[(i + 1) % segs.len()];
            let (_, end) = ends(s);
            let (start, _) = ends(next);
            let tol = 1e-12 * end.length().max(1.0);
            assert!(
                (end - start).length() <= tol,
                "segment {i} ends at {end:?}, next starts at {start:?}"
            );
        }
    }

    /// A face of a cylinder: its rectangle lies flat as the unrolled rectangle, with its four
    /// lines meeting end to end (the same doubles).
    #[test]
    fn a_cylinders_rectangle_lies_flat_as_its_unrolled_rectangle() {
        let chart = Chart::of(&cyl(10.0), 0.0).unwrap();
        let flat = develop_face(
            &Kernel::default(),
            &chart,
            &[rect(0.0, HALF_PI, 0.0, 5.0)],
            1e-6,
        )
        .unwrap();
        let [edges] = flat.loops.as_slice() else {
            panic!("not one loop");
        };
        assert_eq!(line_of(&edges[0]).0, Vec2::ZERO);
        for pair in edges.windows(2) {
            assert_eq!(line_of(&pair[0]).1, line_of(&pair[1]).0);
        }
        let area = Loop2 {
            segs: segs_of(edges),
        }
        .signed_area()
        .unwrap();
        let want = 5.0 * PI * 5.0;
        assert!((area.value - want).abs() <= area.bound + 1e-12 * want);

        let deep = Chart::of(&cyl(10.0), 1.0).unwrap();
        let flat = develop_face(
            &Kernel::default(),
            &deep,
            &[rect(0.0, HALF_PI, 0.0, 5.0)],
            1e-6,
        )
        .unwrap();
        let area = Loop2 {
            segs: segs_of(&flat.loops[0]),
        }
        .signed_area()
        .unwrap();
        let want = 11.0 / 2.0 * PI * 5.0;
        assert!((area.value - want).abs() <= area.bound + 1e-12 * want);
    }

    /// A cone's band lies flat as a sector of an annulus: its two parallels are arcs, its two
    /// rulings lines, and the loop is closed with the sector's signed area.
    #[test]
    fn a_cones_band_lies_flat_as_a_sector_of_an_annulus() {
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let flat = develop_face(
            &Kernel::default(),
            &chart,
            &[rect(0.0, HALF_PI, 0.0, 2.0)],
            1e-6,
        )
        .unwrap();
        let segs = segs_of(&flat.loops[0]);
        let kinds: Vec<bool> = segs.iter().map(|s| matches!(s, Seg2::Arc { .. })).collect();
        assert_eq!(kinds, vec![true, false, true, false]);
        assert_closed(&segs);

        let sin = det::sin(0.4);
        let phi = HALF_PI * sin;
        let rho0 = 1.0 / sin;
        let rho1 = (1.0 + 2.0 * det::tan(0.4)) / sin;
        let want = phi / 2.0 * (rho1 * rho1 - rho0 * rho0);
        let area = Loop2 { segs }.signed_area().unwrap();
        assert!((area.value - want).abs() <= area.bound + 1e-12 * want);
    }

    /// A cone's band at parameters that are not dyadic closes in the flat: its arcs' rounded ends
    /// are within their proved bounds of the rulings' starts.
    #[test]
    fn a_cones_band_at_inexact_parameters_closes_in_the_flat() {
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let flat = develop_face(
            &Kernel::default(),
            &chart,
            &[rect(0.1, 0.9, 0.2, 0.8)],
            1e-6,
        )
        .unwrap();
        assert_eq!(flat.loops.len(), 1);
    }

    /// A ruling to the apex ends at the flat's origin exactly, and a depth that puts the
    /// apex's far end behind the neutral surface's apex is refused.
    #[test]
    fn a_ruling_to_the_apex_ends_at_the_flat_origin() {
        let chart = Chart::of(&cone(0.0, 0.4), 0.0).unwrap();
        let flat = develop_face(
            &Kernel::default(),
            &chart,
            &[vec![
                seg([0.3, 2.0], [0.3, 0.0]),
                seg([0.3, 0.0], [0.3, 2.0]),
            ]],
            1e-6,
        )
        .unwrap();
        let (_, b) = line_of(&flat.loops[0][0]);
        assert_eq!(b, Vec2::ZERO);

        let past = Chart::of(&cone(0.0, 0.4), -0.1).unwrap();
        match develop_face(
            &Kernel::default(),
            &past,
            &[vec![seg([0.3, 2.0], [0.3, 0.0])]],
            1e-6,
        ) {
            Err(e) => assert!(matches!(
                e.develop_failure(),
                Some(DevelopFailure::PastApex { .. })
            )),
            Ok(_) => panic!("a point past the apex was laid flat"),
        }
    }

    /// A planar face's quadratic spline edge maps by its control points, and its straight
    /// edge stays a line.
    #[test]
    fn a_planes_spline_edge_maps_by_its_controls() {
        let plane = Surface::Plane {
            origin: [0.0, 0.0, 0.0],
            u_axis: [2.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
        };
        let chart = Chart::of(&plane, 0.0).unwrap();
        let spline = Curve2::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]],
        };
        let flat = develop_face(
            &Kernel::default(),
            &chart,
            &[vec![spline, seg([2.0, 0.0], [0.0, 0.0])]],
            1e-6,
        )
        .unwrap();
        let [e0, e1] = flat.loops[0].as_slice() else {
            panic!("not two edges");
        };
        match e0 {
            FlatEdge::Curve {
                curve: Curve2::Spline { points, .. },
                ..
            } => {
                assert_eq!(points, &vec![[0.0, 0.0], [2.0, 1.0], [4.0, 0.0]]);
            }
            other => panic!("not a polynomial curve: {other:?}"),
        }
        assert_eq!(line_of(e1), (Vec2::new(4.0, 0.0), Vec2::new(0.0, 0.0)));
    }

    /// A cone's face with a spiral edge lies flat: its parallel is an arc, its ruling a line, and
    /// the spiral's spans start and end at the line's end and the arc's start.
    #[test]
    fn a_cones_face_with_a_spiral_edge_lies_flat() {
        let k = Kernel::default();
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let spiral = seg([1.0, 1.0], [0.0, 0.0]);
        let boundary = vec![
            seg([0.0, 0.0], [1.0, 0.0]),
            seg([1.0, 0.0], [1.0, 1.0]),
            spiral,
        ];
        let flat = develop_face(&k, &chart, &[boundary], 1e-6).unwrap();
        let [edges] = flat.loops.as_slice() else {
            panic!("not one loop");
        };
        let [arc, line, FlatEdge::Spans { spans, bound }] = edges.as_slice() else {
            panic!("not an arc, a line and spans: {edges:?}");
        };
        let FlatEdge::Seg {
            seg: arc_seg @ Seg2::Arc { .. },
            ..
        } = arc
        else {
            panic!("the parallel is not an arc: {arc:?}");
        };
        let (arc_start, _) = ends(arc_seg);
        let (_, line_end) = line_of(line);
        let first = spans.first().expect("a span");
        let last = spans.last().expect("a span");
        let slack = bound + gamma(64) * (1.0 + det::tan(0.4)) / det::sin(0.4);
        assert!((first.point(first.t[0]) - line_end).length() <= slack);
        assert!((last.point(last.t[1]) - arc_start).length() <= slack);
    }

    /// A face with no loop, and a loop with no edge, have no boundary to lay flat: both are refused.
    #[test]
    fn a_face_with_no_boundary_is_refused_no_loop() {
        let chart = Chart::of(&cyl(10.0), 0.0).unwrap();
        match develop_face(&Kernel::default(), &chart, &[], 1e-6) {
            Err(e) => assert_eq!(e.develop_failure(), Some(&DevelopFailure::NoLoops)),
            Ok(_) => panic!("a face with no loop was laid flat"),
        }
    }

    #[test]
    fn a_face_with_no_boundary_is_refused_empty_loop() {
        let chart = Chart::of(&cyl(10.0), 0.0).unwrap();
        match develop_face(
            &Kernel::default(),
            &chart,
            &[rect(0.0, HALF_PI, 0.0, 5.0), vec![]],
            1e-6,
        ) {
            Err(e) => assert_eq!(e.develop_failure(), Some(&DevelopFailure::NoLoops)),
            Ok(_) => panic!("a loop with no edge was laid flat"),
        }
    }

    /// The two circles of a cylinder's band, each one edge round the seam, are refused open.
    #[test]
    fn a_cylinders_band_round_its_seam_is_refused_open() {
        let chart = Chart::of(&cyl(10.0), 0.0).unwrap();
        let seam = vec![
            vec![seg([0.0, 0.0], [2.0 * PI, 0.0])],
            vec![seg([2.0 * PI, 5.0], [0.0, 5.0])],
        ];
        match develop_face(&Kernel::default(), &chart, &seam, 1e-6) {
            Err(e) => assert!(matches!(
                e.develop_failure(),
                Some(DevelopFailure::LoopOpen { index: 0, .. })
            )),
            Ok(_) => panic!("a band's loop round its seam was laid flat"),
        }
    }

    /// A backward use's pcurve runs the other way as the same curve: points reversed, knots negated.
    #[test]
    fn a_backward_use_runs_its_pcurve_the_other_way() {
        let c = Curve2::Spline {
            knots: vec![0.0, 0.0, 2.0, 2.0],
            points: vec![[1.0, 0.0], [1.0, 5.0]],
        };
        assert_eq!(along(&c, true), c);
        assert_eq!(
            along(&c, false),
            Curve2::Spline {
                knots: vec![-2.0, -2.0, -0.0, -0.0],
                points: vec![[1.0, 5.0], [1.0, 0.0]],
            }
        );
        let r = Curve2::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![[1.0, 0.0, 1.0], [0.5, 0.5, 0.5], [0.0, 1.0, 1.0]],
        };
        assert_eq!(along(&along(&r, false), false), r);
    }

    /// A moved span's bound grows by the rounding of its rotated end rates, though its end points
    /// are the origin.
    #[test]
    fn a_moved_span_bound_carries_the_rate_rounding() {
        use crate::develop::rigid::Rigid2;
        let span = FlatSpan {
            t: [0.0, 1.0],
            p: [Vec2::ZERO, Vec2::ZERO],
            d: [Vec2::new(1.0, 0.0), Vec2::new(0.0, 2.0)],
            bound: 0.0,
        };
        let e = FlatEdge::Spans {
            spans: vec![span],
            bound: 0.0,
        };
        let FlatEdge::Spans { bound, .. } = e.moved(&Rigid2::turn(0.3)).unwrap() else {
            panic!("not spans");
        };
        assert!(bound > 0.0, "{bound}");
    }

    /// A flat edge moved by a quarter turn and a shift ends where its ends move to, within its bounds.
    #[test]
    fn a_flat_edge_moves_with_its_ends() {
        use crate::develop::rigid::Rigid2;
        let m = Rigid2::turn(HALF_PI).then(&Rigid2::shifted(Vec2::new(10.0, 0.0)));
        let e = FlatEdge::Seg {
            seg: Seg2::Line {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(4.0, 0.0),
            },
            ends: [0.0, 0.0],
        };
        let ([a, b], [ea, eb]) = e.moved(&m).unwrap().ends().unwrap();
        assert!((a - Vec2::new(10.0, 0.0)).length() <= ea + 1e-15);
        assert!((b - Vec2::new(10.0, 4.0)).length() <= eb);
        assert!(eb > 0.0 && eb < 1e-13);
        let face = FlatFace {
            loops: vec![vec![e.clone()]],
        };
        assert_eq!(
            face.moved(&Rigid2::IDENTITY).unwrap().loops[0][0]
                .ends()
                .unwrap()
                .0,
            e.ends().unwrap().0
        );
        assert_eq!(face.bound(), 0.0);
    }

    /// Images with one chord are one curve only as one arc: a line is not the arc over it (its
    /// sagitta 1), an arc is not its mirror image (a turn apart), and an arc run back is itself.
    #[test]
    fn images_with_one_chord_are_one_curve_only_as_one_arc() {
        let n = &Uncertainty::NONE;
        // An arc's ends carry their sine's and cosine's rounding.
        let seg = |seg| FlatEdge::Seg {
            seg,
            ends: [1e-15, 1e-15],
        };
        let line = seg(Seg2::Line {
            a: Vec2::new(0.0, 0.0),
            b: Vec2::new(2.0, 0.0),
        });
        let arc = |start: f64, sweep: f64| {
            seg(Seg2::Arc {
                center: Vec2::new(1.0, 0.0),
                radius: 1.0,
                start,
                sweep,
            })
        };
        let over = arc(PI, -PI);
        let under = arc(PI, PI);
        let back = arc(0.0, PI);
        let apart = |r: Result<()>| match r.unwrap_err().develop_failure() {
            Some(DevelopFailure::ImagesApart { gap, .. }) => *gap,
            other => panic!("{other:?}"),
        };
        assert!((apart(same_image(&line, n, &over, n, false)) - 1.0).abs() <= 1e-12);
        assert!((apart(same_image(&over, n, &under, n, false)) - 2.0 * PI).abs() <= 1e-12);
        same_image(&over, n, &back, n, true).unwrap();
        same_image(&line, n, &line, n, false).unwrap();
        let shifted = seg(Seg2::Line {
            a: Vec2::new(0.0, 0.0),
            b: Vec2::new(2.0, 1e-3),
        });
        assert!(apart(same_image(&line, n, &shifted, n, false)) >= 1e-3);
        let curve = FlatEdge::Curve {
            curve: Curve2::Spline {
                knots: vec![0.0, 0.0, 1.0, 1.0],
                points: vec![[0.0, 0.0], [2.0, 0.0]],
            },
            ends: [0.0, 0.0],
            points: 0.0,
        };
        same_image(&line, n, &curve, n, false).unwrap();
        same_image(&curve, n, &line, n, false).unwrap();
        assert_eq!(
            same_image(&over, n, &curve, n, false)
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
    }

    /// Splines on one knot vector are one curve by their control points, run either way.
    #[test]
    fn curves_on_one_knot_vector_are_one_curve_by_their_control_points() {
        let n = &Uncertainty::NONE;
        let make = |knots: Vec<f64>, mid: f64| FlatEdge::Curve {
            curve: Curve2::Spline {
                knots,
                points: vec![[0.0, 0.0], [1.0, 1.0 + mid], [2.0, -1.0], [3.0, 0.0]],
            },
            ends: [1e-15; 2],
            points: 1e-15,
        };
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let a = make(knots.clone(), 0.0);
        same_image(&a, n, &a, n, false).unwrap();
        match same_image(&a, n, &make(knots.clone(), 1e-3), n, false)
            .unwrap_err()
            .develop_failure()
        {
            Some(DevelopFailure::ImagesApart { gap, .. }) => assert!((gap - 1e-3).abs() <= 1e-12),
            other => panic!("{other:?}"),
        }
        let FlatEdge::Curve {
            curve,
            ends,
            points,
        } = &a
        else {
            panic!("not a curve");
        };
        let back = FlatEdge::Curve {
            curve: along(curve, false),
            ends: [ends[1], ends[0]],
            points: *points,
        };
        same_image(&a, n, &back, n, true).unwrap();
        assert_eq!(
            same_image(
                &a,
                n,
                &make(vec![0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0], 0.0),
                n,
                false
            )
            .unwrap_err()
            .develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
    }

    /// Spans on one node set are one curve by their Bézier points, and a line by its hull.
    #[test]
    fn spans_on_one_node_set_are_one_curve_by_their_hull() {
        let n = &Uncertainty::NONE;
        let one = Vec2::new(1.0, 0.0);
        let spans = |t: [[f64; 2]; 2], d0: Vec2| FlatEdge::Spans {
            spans: vec![
                FlatSpan {
                    t: t[0],
                    p: [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)],
                    d: [d0, one],
                    bound: 1e-12,
                },
                FlatSpan {
                    t: t[1],
                    p: [Vec2::new(1.0, 0.0), Vec2::new(2.0, 0.0)],
                    d: [one, one],
                    bound: 1e-12,
                },
            ],
            bound: 1e-12,
        };
        let a = spans([[0.0, 1.0], [1.0, 2.0]], one);
        let line = FlatEdge::Seg {
            seg: Seg2::Line {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(2.0, 0.0),
            },
            ends: [0.0, 0.0],
        };
        same_image(&a, n, &a, n, false).unwrap();
        same_image(&a, n, &reversed_edge(&a), n, true).unwrap();
        same_image(&a, n, &line, n, false).unwrap();
        same_image(&line, n, &a, n, false).unwrap();
        let bent = spans([[0.0, 1.0], [1.0, 2.0]], Vec2::new(1.0, 0.3));
        match same_image(&bent, n, &line, n, false)
            .unwrap_err()
            .develop_failure()
        {
            Some(DevelopFailure::ImagesApart { gap, .. }) => assert!((gap - 0.1).abs() <= 1e-12),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            same_image(&a, n, &spans([[0.0, 0.5], [0.5, 2.0]], one), n, false)
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
    }

    /// An unclamped spline's ends are not its end control points: it has no ends to compare, and
    /// against a line it is refused though its control points lie on the line.
    #[test]
    fn an_unclamped_spline_against_a_line_is_refused() {
        let n = &Uncertainty::NONE;
        let line = FlatEdge::Seg {
            seg: Seg2::Line {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(3.0, 0.0),
            },
            ends: [0.0; 2],
        };
        let uniform = FlatEdge::Curve {
            curve: Curve2::Spline {
                knots: (0..8).map(f64::from).collect(),
                points: vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]],
            },
            ends: [0.0; 2],
            points: 0.0,
        };
        assert_eq!(
            same_image(&uniform, n, &line, n, false)
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
        assert_eq!(
            uniform.ends().unwrap_err().develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
        assert_eq!(
            uniform
                .moved(&Rigid2::IDENTITY)
                .unwrap_err()
                .develop_failure(),
            Some(&DevelopFailure::NoExactImage)
        );
    }

    /// An arc on its line's ends whose sagitta passes twice its ends' bound is apart, though the
    /// sagitta is within the sum of that bound and the ends' own allowances.
    #[test]
    fn an_arc_against_a_line_meets_each_allowance_on_its_own() {
        let n = &Uncertainty::NONE;
        let (e, sagitta) = (1e-3, 3e-3);
        let radius = (1.0 + sagitta * sagitta) / (2.0 * sagitta);
        let below = radius - sagitta;
        let phi = det::atan2(below, 1.0);
        let arc = FlatEdge::Seg {
            seg: Seg2::Arc {
                center: Vec2::new(1.0, -below),
                radius,
                start: PI - phi,
                sweep: -(PI - 2.0 * phi),
            },
            ends: [e, e],
        };
        let line = FlatEdge::Seg {
            seg: Seg2::Line {
                a: Vec2::new(0.0, 0.0),
                b: Vec2::new(2.0, 0.0),
            },
            ends: [e, e],
        };
        match same_image(&arc, n, &line, n, false)
            .unwrap_err()
            .develop_failure()
        {
            Some(DevelopFailure::ImagesApart { gap, .. }) => {
                assert!((gap - sagitta).abs() <= 1e-12, "{gap}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// Two arcs are compared by their data: the two ways round between one pair of ends differ by
    /// a whole turn of angle, and an arc with two more turns, whose ends and middle are the
    /// same points, is apart.
    #[test]
    fn arcs_are_compared_by_their_data() {
        let n = &Uncertainty::NONE;
        let arc = |center: Vec2, radius: f64, start: f64, sweep: f64| FlatEdge::Seg {
            seg: Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            },
            ends: [1e-9; 2],
        };
        let gap = |r: Result<()>| match r.unwrap_err().develop_failure() {
            Some(DevelopFailure::ImagesApart { gap, .. }) => *gap,
            other => panic!("{other:?}"),
        };
        let a = arc(Vec2::ZERO, 1.0, -0.75 * PI, 1.5 * PI);
        let b = arc(Vec2::ZERO, 1.0, -0.75 * PI, -0.5 * PI);
        assert!((gap(same_image(&a, n, &b, n, false)) - 2.0 * PI).abs() <= 1e-12);
        same_image(&a, n, &a, n, false).unwrap();
        // The same arc with two more turns: its ends and its middle are the same points, its
        // quarter points opposite, so no comparison of the three samples tells them apart.
        let once = arc(Vec2::ZERO, 1.0, 0.3, 1.0);
        let thrice = arc(Vec2::ZERO, 1.0, 0.3, 1.0 + 4.0 * PI);
        assert!((gap(same_image(&once, n, &thrice, n, false)) - 4.0 * PI).abs() <= 1e-12);
    }

    /// Mirroring twice is the identity, and an arc mirrored turns the other way about its mirrored centre.
    #[test]
    fn a_flat_face_mirrored_twice_is_itself() {
        let arc = FlatEdge::Seg {
            seg: Seg2::Arc {
                center: Vec2::new(1.0, 2.0),
                radius: 3.0,
                start: 0.5,
                sweep: 1.0,
            },
            ends: [1e-15, 2e-15],
        };
        let line = FlatEdge::Seg {
            seg: Seg2::Line {
                a: Vec2::new(0.0, 1.0),
                b: Vec2::new(2.0, -1.0),
            },
            ends: [0.0, 0.0],
        };
        let face = FlatFace {
            loops: vec![vec![arc, line]],
        };
        let once = face.mirrored();
        assert_eq!(
            once.loops[0][0],
            FlatEdge::Seg {
                seg: Seg2::Arc {
                    center: Vec2::new(1.0, -2.0),
                    radius: 3.0,
                    start: -0.5,
                    sweep: -1.0,
                },
                ends: [1e-15, 2e-15],
            }
        );
        assert_eq!(once.mirrored(), face);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
