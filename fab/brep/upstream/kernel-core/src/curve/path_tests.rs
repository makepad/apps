
    use crate::math::det;
    use std::f64::consts::PI;

    use super::*;
    use crate::curve::line::Line;

    const TOL: PathTolerances = PathTolerances {
        gap: 1e-9,
        turn: 1e-12,
        length: 1e-12,
        closed: 1e-6,
    };

    fn line(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_line_segment(3, a, b, None).unwrap())
    }

    fn arc_about_z(k: &Kernel, centre: Point3, radius: f64, start: f64, end: f64) -> PathPiece {
        let d = ArcDefinition {
            centre,
            axis: Vec3::Z,
            reference: Vec3::X,
            radius,
            start,
            end,
        };
        PathPiece::of_arc(k, &d).unwrap()
    }

    #[test]
    fn a_profile_splits_into_the_loops_it_closes() {
        let k = Kernel::default();
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let square = |x: f64, s: f64| {
            vec![
                line(p(x, 0.0), p(x + s, 0.0)),
                line(p(x + s, 0.0), p(x + s, s)),
                line(p(x + s, s), p(x, s)),
                line(p(x, s), p(x, 0.0)),
            ]
        };
        // one run of the first n curves
        let one = |n: usize| std::iter::once(0..n).collect::<Vec<_>>();
        let two = [square(0.0, 4.0), square(1.0, 1.0)].concat();
        assert_eq!(loop_runs(&k, &two, 1e-6).unwrap(), vec![0..4, 4..8]);
        assert!(ends_meet(&k, &square(0.0, 4.0), 1e-6).unwrap());
        // the second loop ends at its own start, not the first one's
        assert!(!ends_meet(&k, &two, 1e-6).unwrap());
        // a loop and a curve left over: one run of all of them
        let mut open = square(0.0, 4.0);
        open.push(line(p(10.0, 0.0), p(11.0, 0.0)));
        assert_eq!(loop_runs(&k, &open, 1e-6).unwrap(), one(5));
        assert!(!ends_meet(&k, &open, 1e-6).unwrap());
        assert_eq!(loop_runs(&k, &[], 1e-6).unwrap(), one(0));
        assert!(!ends_meet(&k, &[], 1e-6).unwrap());
        // the last end 1e-7 short of the start still closes within 1e-6, not within 1e-8
        let mut near = square(0.0, 4.0);
        near[3] = line(p(0.0, 4.0), p(0.0, 1e-7));
        assert_eq!(loop_runs(&k, &near, 1e-6).unwrap(), one(4));
        assert!(ends_meet(&k, &near, 1e-6).unwrap());
        assert!(!ends_meet(&k, &near, 1e-8).unwrap());
    }

    #[test]
    fn collinear_lines_are_one_line() {
        let k = Kernel::default();
        let a = line(Point3::ZERO, Point3::new(3.0, 4.0, 0.0));
        let b = line(Point3::new(3.0, 4.0, 0.0), Point3::new(6.0, 8.0, 0.0));
        let PathShape::Is(l) = path_as_line(&k, &[&a, &b], &TOL).unwrap() else {
            panic!()
        };
        assert!((l.length - 10.0).abs() < 1e-14);
        assert!((l.direction - Vec3::new(0.6, 0.8, 0.0)).length() < 1e-15);
        // Bent by 1e-3 radians: not one line.
        let c = line(Point3::new(6.0, 8.0, 0.0), Point3::new(9.0, 12.0, 0.005));
        assert_eq!(
            path_as_line(&k, &[&a, &b, &c], &TOL).unwrap(),
            PathShape::Not
        );
        // Apart.
        let d = line(Point3::new(6.0, 8.0, 1e-6), Point3::new(9.0, 12.0, 1e-6));
        assert_eq!(
            path_as_line(&k, &[&a, &b, &d], &TOL).unwrap(),
            PathShape::Not
        );
        // Ends exactly the gap apart: not decided.
        let loose = PathTolerances { gap: 1.0, ..TOL };
        let e = line(Point3::new(7.0, 8.0, 0.0), Point3::new(10.0, 12.0, 0.0));
        assert_eq!(
            path_as_line(&k, &[&b, &e], &loose).unwrap(),
            PathShape::Undecided(PathDoubt {
                piece: 1,
                check: PathCheck::Gap
            })
        );
        // Back along itself: not one line.
        let back = line(Point3::new(6.0, 8.0, 0.0), Point3::new(3.0, 4.0, 0.0));
        assert_eq!(
            path_as_line(&k, &[&a, &b, &back], &TOL).unwrap(),
            PathShape::Not
        );
    }

    #[test]
    fn a_path_bent_within_the_turn_tolerance_but_off_its_gap_is_not_a_line() {
        // Ten lines 10 long, alternating between 0 and 1.3e-6 radians: each direction
        // within 1 - cos 1e-12 of the first, but the path's points up to 6.5e-5 off
        // the line its first direction gives, far beyond the gap.
        let k = Kernel::default();
        let mut p = Point3::ZERO;
        let mut curves = Vec::new();
        for i in 0..10 {
            let a = if i % 2 == 0 { 0.0 } else { 1.3e-6_f64 };
            let q = p + Vec3::new(det::cos(a), det::sin(a), 0.0) * 10.0;
            curves.push(line(p, q));
            p = q;
        }
        let refs: Vec<&Curve> = curves.iter().collect();
        assert_eq!(path_as_line(&k, &refs, &TOL).unwrap(), PathShape::Not);
        // With a gap that takes the bend in, it is the chord: the sweep ends at the end.
        let loose = PathTolerances { gap: 1e-4, ..TOL };
        let PathShape::Is(l) = path_as_line(&k, &refs, &loose).unwrap() else {
            panic!()
        };
        assert!((l.direction * l.length - p).length() < 1e-12);
    }

    #[test]
    fn arcs_about_one_axis_turn_their_sum() {
        let k = Kernel::default();
        let path = [
            arc_about_z(&k, Point3::ZERO, 2.0, 0.0, 0.5 * PI),
            arc_about_z(&k, Point3::ZERO, 2.0, 0.5 * PI, 1.5 * PI),
        ];
        let PathShape::Is(a) = path_as_arc(&k, &path, &TOL).unwrap() else {
            panic!()
        };
        assert_eq!(a.axis, Vec3::Z);
        assert!((a.angle - 1.5 * PI).abs() < 1e-15);
        // Another centre.
        let off = [
            arc_about_z(&k, Point3::ZERO, 2.0, 0.0, 0.5 * PI),
            arc_about_z(&k, Point3::new(0.0, 0.0, 1e-6), 2.0, 0.5 * PI, PI),
        ];
        assert_eq!(path_as_arc(&k, &off, &TOL).unwrap(), PathShape::Not);
        // A line is no arc.
        let l = PathPiece::of_curve(line(Point3::ZERO, Point3::X));
        assert_eq!(path_as_arc(&k, &[l], &TOL).unwrap(), PathShape::Not);
    }

    #[test]
    fn arcs_whose_axes_turn_within_the_turn_tolerance_are_not_one_arc() {
        // Two quarter arcs of radius 1000, the second's axis turned 1e-6 radians about
        // its start's radius: 1 - cos is 5e-13, within 1e-12, but its end is 1e-3 off the
        // first's circle.
        let k = Kernel::default();
        let first = arc_about_z(&k, Point3::ZERO, 1000.0, 0.0, 0.5 * PI);
        let tilted = ArcDefinition {
            centre: Point3::ZERO,
            axis: Vec3::new(1e-6, 0.0, 1.0),
            reference: Vec3::Y,
            radius: 1000.0,
            start: 0.0,
            end: 0.5 * PI,
        };
        let path = [first, PathPiece::of_arc(&k, &tilted).unwrap()];
        assert_eq!(path_as_arc(&k, &path, &TOL).unwrap(), PathShape::Not);
    }

    #[test]
    fn a_line_into_a_tangent_arc_is_two_segments() {
        let k = Kernel::default();
        // Along x to (2, 0, 0), then a quarter turn about z through (2, 1, 0), radius 1.
        let l = PathPiece::of_curve(line(Point3::ZERO, Point3::new(2.0, 0.0, 0.0)));
        let d = ArcDefinition {
            centre: Point3::new(2.0, 1.0, 0.0),
            axis: Vec3::Z,
            reference: Vec3::new(0.0, -1.0, 0.0),
            radius: 1.0,
            start: 0.0,
            end: 0.5 * PI,
        };
        let path = [l.clone(), PathPiece::of_arc(&k, &d).unwrap()];
        let PathShape::Is(segs) = path_as_segments(&k, &path, &TOL).unwrap() else {
            panic!()
        };
        assert_eq!(segs.len(), 2);
        assert!((segs[0].length().unwrap() - 2.0).abs() < 1e-15);
        assert!((segs[1].length().unwrap() - 0.5 * PI).abs() < 1e-15);
        // Turned the other way: the arc leaves backwards.
        let back = ArcDefinition {
            axis: Vec3::new(0.0, 0.0, -1.0),
            ..d
        };
        let kinked = [l.clone(), PathPiece::of_arc(&k, &back).unwrap()];
        assert_eq!(path_as_segments(&k, &kinked, &TOL).unwrap(), PathShape::Not);
        // One piece is not segments.
        assert_eq!(
            path_as_segments(&k, &path[..1], &TOL).unwrap(),
            PathShape::Not
        );
    }

    #[test]
    fn segments_that_kink_part_or_turn_backwards_do_not_join() {
        let along = |a: Point3, b: Point3| Segment::Line { start: a, end: b };
        let good = [
            along(Point3::ZERO, Point3::new(4.0, 0.0, 0.0)),
            Segment::Arc {
                start: Point3::new(4.0, 0.0, 0.0),
                centre: Point3::new(4.0, 2.0, 0.0),
                axis: Vec3::Z,
                angle: 0.5 * PI,
            },
        ];
        assert_eq!(segments_join(&good, &TOL), PathShape::Is(()));
        // A kink: along x, then along y.
        let kink = [
            along(Point3::ZERO, Point3::new(4.0, 0.0, 0.0)),
            along(Point3::new(4.0, 0.0, 0.0), Point3::new(4.0, 4.0, 0.0)),
        ];
        assert_eq!(segments_join(&kink, &TOL), PathShape::Not);
        // Apart.
        let apart = [
            along(Point3::ZERO, Point3::new(4.0, 0.0, 0.0)),
            along(Point3::new(5.0, 0.0, 0.0), Point3::new(9.0, 0.0, 0.0)),
        ];
        assert_eq!(segments_join(&apart, &TOL), PathShape::Not);
        // A negative turn, a zero turn, more than a turn.
        for angle in [-0.5 * PI, 0.0, TAU + 1e-6] {
            let mut bad = good;
            bad[1] = Segment::Arc {
                start: Point3::new(4.0, 0.0, 0.0),
                centre: Point3::new(4.0, 2.0, 0.0),
                axis: Vec3::Z,
                angle,
            };
            assert_eq!(segments_join(&bad, &TOL), PathShape::Not, "{angle}");
        }
        // The arc's start where the line ends, but the arc turning the other way.
        let mut back = good;
        back[1] = Segment::Arc {
            start: Point3::new(4.0, 0.0, 0.0),
            centre: Point3::new(4.0, 2.0, 0.0),
            axis: Vec3::new(0.0, 0.0, -1.0),
            angle: 0.5 * PI,
        };
        assert_eq!(segments_join(&back, &TOL), PathShape::Not);
        assert_eq!(segments_join(&[], &TOL), PathShape::Not);
    }

    #[test]
    fn a_square_is_a_closed_loop_and_an_apex_above_it_is_off_its_plane() {
        let k = Kernel::default();
        let p = [
            Point3::ZERO,
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(2.0, 2.0, 0.0),
            Point3::new(0.0, 2.0, 0.0),
        ];
        let sq: Vec<Curve> = (0..4).map(|i| line(p[i], p[(i + 1) % 4])).collect();
        assert_eq!(closed_loop(&k, &sq, 1e-6).unwrap(), Verdict::Yes);
        assert_eq!(closed_loop(&k, &sq[..3], 1e-6).unwrap(), Verdict::No);
        assert_eq!(closed_loop(&k, &[], 1e-6).unwrap(), Verdict::No);
        // Size 2 sqrt 2 from the first corner: 1e-9 of it is 2.8e-9.
        assert_eq!(
            point_off_plane_of(&k, &sq, Point3::new(1.0, 1.0, 3.0), 1e-9).unwrap(),
            Verdict::Yes
        );
        assert_eq!(
            point_off_plane_of(&k, &sq, Point3::new(1.0, 1.0, 1e-9), 1e-9).unwrap(),
            Verdict::No
        );
        assert_eq!(
            point_off_plane_of(&k, &sq, Point3::new(5.0, 7.0, 0.0), 1e-9).unwrap(),
            Verdict::No
        );
    }

    #[test]
    fn a_closed_path_is_not_segments() {
        let k = Kernel::default();
        let path = [
            arc_about_z(&k, Point3::ZERO, 1.0, 0.0, PI),
            arc_about_z(&k, Point3::ZERO, 1.0, PI, TAU),
        ];
        assert_eq!(path_as_segments(&k, &path, &TOL).unwrap(), PathShape::Not);
    }

    #[test]
    fn a_closed_path_of_arcs_is_closed_segments_and_an_open_one_is_not() {
        let k = Kernel::default();
        let path = [
            arc_about_z(&k, Point3::ZERO, 1.0, 0.0, PI),
            arc_about_z(&k, Point3::ZERO, 1.0, PI, TAU),
        ];
        let PathShape::Is(segs) = path_as_closed_segments(&k, &path, &TOL).unwrap() else {
            panic!()
        };
        assert_eq!(segs.len(), 2);
        assert_eq!(segments_close(&segs, &TOL), PathShape::Is(()));
        // Three quarters round: the ends apart.
        let open = [
            arc_about_z(&k, Point3::ZERO, 1.0, 0.0, PI),
            arc_about_z(&k, Point3::ZERO, 1.0, PI, 1.5 * PI),
        ];
        assert_eq!(
            path_as_closed_segments(&k, &open, &TOL).unwrap(),
            PathShape::Not
        );
        // A loop whose closing join kinks: from (2, 0) along x, three quarters of a turn
        // about (4, 2) to (2, 2), down to the start, arriving along -y where it left along x.
        let kinked = [
            Segment::Line {
                start: Point3::new(2.0, 0.0, 0.0),
                end: Point3::new(4.0, 0.0, 0.0),
            },
            Segment::Arc {
                start: Point3::new(4.0, 0.0, 0.0),
                centre: Point3::new(4.0, 2.0, 0.0),
                axis: Vec3::Z,
                angle: 1.5 * PI,
            },
            Segment::Line {
                start: Point3::new(2.0, 2.0, 0.0),
                end: Point3::new(2.0, 0.0, 0.0),
            },
        ];
        assert_eq!(segments_join(&kinked, &TOL), PathShape::Is(()));
        assert_eq!(segments_close(&kinked, &TOL), PathShape::Not);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
