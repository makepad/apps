
    use super::*;
    use crate::math::Vec2;
    use crate::prism::profile::Loop2;
    use std::f64::consts::FRAC_PI_2;

    fn compound_path() -> Vec<Piece> {
        vec![
            Piece::line(Vec3::new(100.0, -200.0, 0.0), Vec3::new(100.0, 0.0, 0.0)).unwrap(),
            Piece::arc(
                Vec3::new(100.0, 0.0, 0.0),
                Vec3::new(0.0, 100.0, 0.0),
                Vec3::ZERO,
                Vec3::Z,
                FRAC_PI_2,
            )
            .unwrap(),
            Piece::arc(
                Vec3::new(0.0, 100.0, 0.0),
                Vec3::new(-100.0, 100.0, 100.0),
                Vec3::new(0.0, 100.0, 100.0),
                Vec3::Y,
                FRAC_PI_2,
            )
            .unwrap(),
            Piece::line(
                Vec3::new(-100.0, 100.0, 100.0),
                Vec3::new(-100.0, 100.0, 300.0),
            )
            .unwrap(),
        ]
    }

    fn near(actual: Vec3, expected: Vec3) {
        assert!(
            actual.distance(expected) < 1e-10,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn a_pieces_own_fields_make_it_again_and_others_are_refused() {
        let mut pieces = compound_path();
        let mut reversed = pieces.clone();
        for p in &mut reversed {
            p.reverse();
        }
        pieces.extend(reversed);
        for p in pieces {
            assert_eq!(Piece::from_parts(p.a, p.b, p.t0, p.t1, p.segment), Ok(p));
        }
        let line = Piece::line(Vec3::ZERO, Vec3::X).unwrap();
        let parts = |a, b, t0, t1| Piece::from_parts(a, b, t0, t1, line.segment);
        assert_eq!(parts(Vec3::X, line.b, line.t0, line.t1), Err(Refusal::Line));
        assert_eq!(parts(line.a, Vec3::Y, line.t0, line.t1), Err(Refusal::Line));
        assert_eq!(parts(line.a, line.b, Vec3::Y, line.t1), Err(Refusal::Line));
        let nan = Vec3::new(f64::NAN, 0.0, 0.0);
        assert_eq!(parts(line.a, line.b, line.t0, nan), Err(Refusal::Line));
        let arc = compound_path()[1];
        let Segment::Arc {
            start,
            centre,
            axis,
            ..
        } = arc.segment
        else {
            panic!("an arc")
        };
        let turned = Segment::Arc {
            start,
            centre,
            axis,
            angle: 1.0,
        };
        assert_eq!(
            Piece::from_parts(arc.a, arc.b, arc.t0, arc.t1, turned),
            Err(Refusal::Arc)
        );
        assert_eq!(
            Piece::from_parts(arc.a, arc.b, arc.t1, arc.t1, arc.segment),
            Err(Refusal::Arc)
        );
        // an arc's axis is the unit axis the constructor keeps: twice it is refused
        let doubled = Segment::Arc {
            start,
            centre,
            axis: axis * 2.0,
            angle: FRAC_PI_2,
        };
        assert_eq!(
            Piece::from_parts(arc.a, arc.b, arc.t0, arc.t1, doubled),
            Err(Refusal::Arc)
        );
        // a tangent off its unit length by more than the tolerance is refused, so a piece taken
        // back always passes orient's tangency test
        let short = line.t1 * (1.0 - 5e-10);
        assert_eq!(parts(line.a, line.b, line.t0, short), Err(Refusal::Line));
    }

    #[test]
    fn traversal_reverses_drawn_curves_but_does_not_sort_picks() {
        let expected = compound_path();
        let mut path = expected.clone();
        path[0].reverse();
        path[2].reverse();
        orient(&mut path).unwrap();
        assert_eq!(path, expected);
        path.swap(1, 2);
        assert_eq!(orient(&mut path), Err(Refusal::Connection(1)));

        let mut corner = [
            Piece::line(Vec3::ZERO, Vec3::X).unwrap(),
            Piece::line(Vec3::X, Vec3::X + Vec3::Y).unwrap(),
        ];
        assert_eq!(orient(&mut corner), Err(Refusal::Tangency(1)));
    }

    #[test]
    fn compound_terminal_frames_carry_the_section_and_its_anchor() {
        let path = compound_path();
        let [start, end] = terminal_planes(&path, Vec2::new(3.0, 7.0), 0.0).unwrap();
        near(Vec3::from(start.origin), Vec3::new(103.0, -200.0, -7.0));
        near(Vec3::from(start.x_axis), -Vec3::X);
        near(Vec3::from(start.y_axis), Vec3::Z);
        near(Vec3::from(end.origin), Vec3::new(-107.0, 103.0, 300.0));
        near(Vec3::from(end.x_axis), -Vec3::Y);
        near(Vec3::from(end.y_axis), Vec3::X);
        near(
            Vec3::from(start.x_axis).cross(Vec3::from(start.y_axis)),
            Vec3::Y,
        );
        near(
            Vec3::from(end.x_axis).cross(Vec3::from(end.y_axis)),
            Vec3::Z,
        );

        let [start, end] = terminal_planes(&path, Vec2::ZERO, 0.0).unwrap();
        near(Vec3::from(start.origin), path[0].a);
        near(Vec3::from(end.origin), path[3].b);
    }

    #[test]
    fn reversing_a_compound_path_keeps_its_endpoints_and_terminal_normals() {
        let mut path = compound_path();
        path.reverse();
        orient(&mut path).unwrap();
        let [start, end] = terminal_planes(&path, Vec2::ZERO, 0.0).unwrap();
        near(Vec3::from(start.origin), Vec3::new(-100.0, 100.0, 300.0));
        near(Vec3::from(end.origin), Vec3::new(100.0, -200.0, 0.0));
        near(
            Vec3::from(start.x_axis).cross(Vec3::from(start.y_axis)),
            -Vec3::Z,
        );
        near(
            Vec3::from(end.x_axis).cross(Vec3::from(end.y_axis)),
            -Vec3::Y,
        );
    }

    fn rectangle(half_width: f64) -> Region2 {
        let a = Vec2::new(-half_width, -2.0);
        let b = Vec2::new(half_width, -2.0);
        let c = Vec2::new(half_width, 2.0);
        let d = Vec2::new(-half_width, 2.0);
        Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Line { a, b },
                    Seg2::Line { a: b, b: c },
                    Seg2::Line { a: c, b: d },
                    Seg2::Line { a: d, b: a },
                ],
            },
            holes: vec![],
        }
    }

    #[test]
    fn bend_clearance_accounts_for_the_anchored_section_enclosure() {
        let path = compound_path();
        check_bend_clearance(&path, &rectangle(10.0), Vec2::ZERO, 0.0).unwrap();
        assert_eq!(
            check_bend_clearance(&path, &rectangle(101.0), Vec2::ZERO, 0.0),
            Err(Refusal::Bend(1))
        );
        assert_eq!(
            check_bend_clearance(&path, &rectangle(10.0), Vec2::new(-91.0, 0.0), 0.0),
            Err(Refusal::Bend(1))
        );
    }

    #[test]
    fn arc_endpoint_agreement_uses_the_absolute_join_gap_at_large_radii() {
        let radius = 1e6;
        let a = Vec3::X * radius;
        let b = Vec3::Y * radius;
        // A relative 1e-6 radius check admits this 0.5 mm gap. The following
        // tangent line would meet the stored endpoint but not the swept circle.
        let displaced = b + Vec3::Y * 0.5;
        assert_eq!(
            Piece::spatial_arc(a, displaced, Vec3::ZERO, Vec3::Z, radius),
            Err(Refusal::Arc)
        );
        for displaced in [displaced, b + Vec3::X * 0.5] {
            assert_eq!(
                Piece::arc(a, displaced, Vec3::ZERO, Vec3::Z, FRAC_PI_2),
                Err(Refusal::Arc)
            );
        }

        // The exact quarter circle still connects to its tangent line. Its
        // terminal plane and reversed traversal keep the analytic endpoints.
        let arc = Piece::spatial_arc(a, b, Vec3::ZERO, Vec3::Z, radius).unwrap();
        let mut path = [arc, Piece::line(b, b - Vec3::X * 100.0).unwrap()];
        orient(&mut path).unwrap();
        let [_, end] = terminal_planes(&[arc], Vec2::ZERO, 0.0).unwrap();
        near(Vec3::from(end.origin), b);
        near(
            Vec3::from(end.x_axis).cross(Vec3::from(end.y_axis)),
            -Vec3::X,
        );
        let mut reversed = arc;
        reversed.reverse();
        let [_, end] = terminal_planes(&[reversed], Vec2::ZERO, 0.0).unwrap();
        near(Vec3::from(end.origin), a);
        near(
            Vec3::from(end.x_axis).cross(Vec3::from(end.y_axis)),
            -Vec3::Y,
        );
    }

    #[test]
    fn round_section_clearance_is_independent_of_section_rotation() {
        let path = [compound_path()[1]];
        let circle = |radius| Region2 {
            outer: Loop2 {
                segs: vec![Seg2::Arc {
                    center: Vec2::ZERO,
                    radius,
                    start: 0.0,
                    sweep: std::f64::consts::TAU,
                }],
            },
            holes: vec![],
        };
        // The true inward reach is 80 for every rotation: the bend clears
        // its axis by 100 - 80 = 20 mm. A rotated box reaches 80 sqrt(2).
        for turn in [0.0, std::f64::consts::FRAC_PI_4, FRAC_PI_2] {
            assert_eq!(
                check_bend_clearance(&path, &circle(80.0), Vec2::ZERO, turn),
                Ok(())
            );
            // Actual axis contact remains a refusal, including after rotation.
            assert_eq!(
                check_bend_clearance(&path, &circle(100.0), Vec2::ZERO, turn),
                Err(Refusal::Bend(0))
            );
        }
    }

    #[test]
    fn nonfinite_circle_and_retained_line_data_are_refused() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                Piece::spatial_arc(Vec3::X, Vec3::Y, Vec3::ZERO, Vec3::Z, value),
                Err(Refusal::Arc)
            );
            assert_eq!(
                Piece::arc(Vec3::X, Vec3::Y, Vec3::ZERO, Vec3::Z, value),
                Err(Refusal::Arc)
            );
            assert_eq!(
                Piece::retained_line(Vec3::ZERO, Vec3::X, [0.0, value]),
                Err(Refusal::Line)
            );
            assert_eq!(
                check_bend_clearance(
                    &compound_path(),
                    &rectangle(10.0),
                    Vec2::new(value, 0.0),
                    0.0
                ),
                Err(Refusal::Frame)
            );
        }
        assert_eq!(
            Piece::spatial_arc(Vec3::X, Vec3::Y, Vec3::ZERO, Vec3::Z * 2.0, 1.0),
            Err(Refusal::Arc)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
