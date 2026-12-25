
    use super::*;

    /// A line 5 from a circle's centre touches a circle of radius 5 at the centre's foot, also
    /// with the radius a rounding error off, and misses or cuts one of radius 4.9 or 5.1.
    #[test]
    fn a_line_touches_a_circle_only_at_one_point() {
        let (a, b) = (Vec2::new(20.0, 0.0), Vec2::new(20.0, 30.0));
        let c = Vec2::new(15.0, 15.0);
        assert_eq!(
            line_touches_circle(a, b, c, 5.0, 1e-7),
            Some(Vec2::new(20.0, 15.0))
        );
        assert_eq!(
            line_touches_circle(b, a, c, 5.0 + 1e-9, 1e-7),
            Some(Vec2::new(20.0, 15.0))
        );
        assert_eq!(line_touches_circle(a, b, c, 4.9, 1e-7), None);
        assert_eq!(line_touches_circle(a, b, c, 5.1, 1e-7), None);
        assert_eq!(line_touches_circle(a, a, c, 5.0, 1e-7), None);
        assert_eq!(line_touches_circle(a, b, c, f64::NAN, 1e-7), None);
    }

    /// Circles touch outside each other where their centres are the radii's sum apart, and
    /// inside where they are the difference apart, from either side; crossing, missing and
    /// concentric circles do not touch.
    #[test]
    fn two_circles_touch_only_at_one_point() {
        let o = Vec2::new(0.0, 0.0);
        assert_eq!(
            circles_touch(o, 10.0, Vec2::new(11.0, 0.0), 1.0, 1e-7),
            Some(Vec2::new(10.0, 0.0))
        );
        assert_eq!(
            circles_touch(o, 10.0, Vec2::new(9.0, 0.0), 1.0, 1e-7),
            Some(Vec2::new(10.0, 0.0))
        );
        assert_eq!(
            circles_touch(Vec2::new(9.0, 0.0), 1.0, o, 10.0, 1e-7),
            Some(Vec2::new(10.0, 0.0))
        );
        assert_eq!(
            circles_touch(Vec2::new(0.0, 11.0), 1.0, o, 10.0, 1e-7),
            Some(Vec2::new(0.0, 10.0))
        );
        for x in [9.5, 10.5, 12.0, 0.0] {
            assert_eq!(
                circles_touch(o, 10.0, Vec2::new(x, 0.0), 1.0, 1e-7),
                None,
                "{x}"
            );
        }
        assert_eq!(circles_touch(o, 1.0, o, 1.0, 1e-7), None);
        assert_eq!(
            circles_touch(o, 1.0, Vec2::new(f64::NAN, 0.0), 1.0, 1e-7),
            None
        );
    }

    /// An L of two 1 x 1 legs with a quarter round of radius 0.25 on the corner at the origin:
    /// five square corners, four of them out and the one inside in, and the round's quarter turn,
    /// the same from the inside whichever way round the outline runs.
    #[test]
    fn an_outlines_turns_are_seen_from_its_inside() {
        use core::f64::consts::FRAC_PI_2;
        let v = Vec2::new;
        let line = |a: Vec2, b: Vec2| Seg2::Line { a, b };
        let ell = [
            line(v(0.25, 0.0), v(2.0, 0.0)),
            line(v(2.0, 0.0), v(2.0, 1.0)),
            line(v(2.0, 1.0), v(1.0, 1.0)),
            line(v(1.0, 1.0), v(1.0, 2.0)),
            line(v(1.0, 2.0), v(0.0, 2.0)),
            line(v(0.0, 2.0), v(0.0, 0.25)),
            Seg2::Arc {
                center: v(0.25, 0.25),
                radius: 0.25,
                start: 2.0 * FRAC_PI_2,
                sweep: FRAC_PI_2,
            },
        ];
        let back: Vec<Seg2> = ell.iter().rev().map(seg_reversed).collect();
        for (outline, corners) in [
            (&ell[..], [0.0, 1.0, 1.0, -1.0, 1.0, 1.0, 0.0]),
            (&back[..], [0.0, 0.0, 1.0, 1.0, -1.0, 1.0, 1.0]),
        ] {
            let arc = if corners[1] == 0.0 { 0 } else { 6 };
            for (i, (at, along)) in outline_turns(outline).into_iter().enumerate() {
                let round = if i == arc { FRAC_PI_2 } else { 0.0 };
                assert!((at - corners[i] * FRAC_PI_2).abs() < 1e-12, "{i}: {at}");
                assert!((along - round).abs() < 1e-12, "{i}: {along}");
            }
        }
    }

    /// A quarter round of radius 2 cut into a 3 x 3 square's corner turns in by 90 degrees along its
    /// way, all but the half steps at its two ends (one of 32 pieces), at places on its circle, the
    /// same whichever way round the outline runs. Lines have no such places.
    #[test]
    fn an_outlines_curves_turn_a_little_at_a_time() {
        use core::f64::consts::FRAC_PI_2;
        let v = Vec2::new;
        let line = |a: Vec2, b: Vec2| Seg2::Line { a, b };
        let cut = [
            line(v(0.0, 0.0), v(3.0, 0.0)),
            line(v(3.0, 0.0), v(3.0, 1.0)),
            Seg2::Arc {
                center: v(3.0, 3.0),
                radius: 2.0,
                start: 3.0 * FRAC_PI_2,
                sweep: -FRAC_PI_2,
            },
            line(v(1.0, 3.0), v(0.0, 3.0)),
            line(v(0.0, 3.0), v(0.0, 0.0)),
        ];
        let back: Vec<Seg2> = cut.iter().rev().map(seg_reversed).collect();
        for outline in [&cut[..], &back[..]] {
            for (s, bends) in outline.iter().zip(outline_bends(outline)) {
                if matches!(s, Seg2::Line { .. }) {
                    assert!(bends.is_empty());
                    continue;
                }
                assert_eq!(bends.len(), 31);
                let turned: f64 = bends.iter().map(|b| b.1).sum();
                assert!((turned + FRAC_PI_2 * 31.0 / 32.0).abs() < 1e-12, "{turned}");
                assert!(
                    bends
                        .iter()
                        .all(|(p, _)| (len2d(*p - v(3.0, 3.0)) - 2.0).abs() < 1e-12)
                );
            }
        }
    }

    /// A path of 1 mm steps along x that turns in by 0.1 at each of its places, out by 0.3 at x = 4,
    /// and in by 1.0 at x = 6: three places lie within 2 mm (0.3), and with the sharp turn 1.2.
    #[test]
    fn a_path_turns_in_most_where_it_turns_sharply() {
        let turn = |i: u32| match i {
            4 => 0.3,
            6 => -1.0,
            _ => -0.1,
        };
        let path: Vec<(Vec2, f64)> = (0..10)
            .map(|i| (Vec2::new(f64::from(i), 0.0), turn(i)))
            .collect();
        assert!((turns_in_within(&path[..4], 2.0) - 0.3).abs() < 1e-12);
        assert!((turns_in_within(&path, 2.0) - 1.2).abs() < 1e-12);
        assert!((turns_in_within(&path, 0.5) - 1.0).abs() < 1e-12);
        assert!(turns_in_within(&[], 2.0).abs() < 1e-12);
    }

    /// The XY plane's frame planes as seen from a direction: square on from +Z, +X or -Y gives
    /// the plane that direction is normal to, each through the given point and right-handed. The
    /// iso direction (1, 1, 1)/sqrt 3 is at cos 1/sqrt 3 to all three normals, so the plane's own
    /// wins; 20 degrees above the horizon looking along +Y, ZX is at cos 20 = 0.940 and XY at
    /// sin 20 = 0.342, so ZX wins, but not within a margin of 0.6.
    #[test]
    fn the_frame_plane_facing_a_direction() {
        let xy = plane_new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        let at = Vec3::new(1.0, 2.0, 3.0);
        let (w, top) = plane_frame_facing(&xy, Vec3::new(0.0, 0.0, 1.0), at, 0.05).unwrap();
        assert_eq!(
            (w, top.origin, plane_normal(&top)),
            (0, at, Vec3::new(0.0, 0.0, 1.0))
        );
        let (w, right) = plane_frame_facing(&xy, Vec3::new(1.0, 0.0, 0.0), at, 0.05).unwrap();
        assert_eq!(
            (w, right.origin, plane_normal(&right)),
            (1, at, Vec3::new(1.0, 0.0, 0.0))
        );
        let (w, front) = plane_frame_facing(&xy, Vec3::new(0.0, -1.0, 0.0), at, 0.05).unwrap();
        assert_eq!(
            (w, front.origin, plane_normal(&front)),
            (2, at, Vec3::new(0.0, 1.0, 0.0))
        );
        let k = 1.0 / 3.0_f64.sqrt();
        for (sx, sy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            assert_eq!(
                plane_frame_facing(&xy, Vec3::new(sx * k, sy * k, k), at, 0.05)
                    .unwrap()
                    .0,
                0
            );
        }
        let (s, c) = (0.342_020_143_325_668_7, 0.939_692_620_785_908_4);
        assert_eq!(
            plane_frame_facing(&xy, Vec3::new(0.0, -c, s), at, 0.05)
                .unwrap()
                .0,
            2
        );
        assert_eq!(
            plane_frame_facing(&xy, Vec3::new(0.0, -c, s), at, 0.6)
                .unwrap()
                .0,
            0
        );
        assert_eq!(
            plane_frame_facing(&xy, Vec3::new(f64::NAN, 0.0, 1.0), at, 0.05),
            None
        );
    }

    /// A circle of radius 1 a million along the x axis meets it where its centre is 0.99999 above
    /// it, about 0.00447 either side, and misses it where the centre is 1.00001 above: the gap of
    /// 1e-5 survives the million (#3598). A centre on the line meets it a radius either side.
    #[test]
    fn a_line_meets_a_circle_far_along_it() {
        let (o, x) = (Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0));
        assert_eq!(line_meets_circle(o, x, Vec2::new(1e6, 1.00001), 1.0), None);
        let [a, b] = line_meets_circle(o, x, Vec2::new(1e6, 0.99999), 1.0).unwrap();
        let half = (1.0_f64 - 0.99999 * 0.99999).sqrt();
        assert!((a.x - (1e6 - half)).abs() < 1e-9 && a.y == 0.0, "{a:?}");
        assert!((b.x - (1e6 + half)).abs() < 1e-9 && b.y == 0.0, "{b:?}");
        let [a, b] = line_meets_circle(o, Vec2::new(0.0, 1.0), Vec2::new(0.0, 5.0), 2.0).unwrap();
        assert_eq!((a, b), (Vec2::new(0.0, 3.0), Vec2::new(0.0, 7.0)));
    }

    /// A cut's corner a hair off a line goes onto it, whatever meets there: the foot of the line
    /// for lines and curves, the circle's meeting with it for an arc (the circle of radius 1 round
    /// (3, 0.6) meets y = 0 at x = 3 ± 0.8).
    /// One farther off than the reach, past the line's ends, or already on it stays, and so does
    /// the end of a side too short to keep its way.
    #[test]
    fn a_loops_corners_a_hair_off_a_line_go_onto_it() {
        use crate::vec_geom::Vec2Geom;
        let v = Vec2::new;
        let line = |a, b| Seg2::Line { a, b };
        let axis = [[v(0.0, 0.0), v(10.0, 0.0)]];
        let onto = |segs: &[Seg2]| loop_corners_onto_lines(segs, &axis, 2e-5, 1e-9);
        let corners = |segs: &[Seg2]| segs.iter().map(seg_start).collect::<Vec<_>>();
        let polygon = |p: &[Vec2]| -> Vec<Seg2> {
            (0..p.len())
                .map(|i| line(p[i], p[(i + 1) % p.len()]))
                .collect()
        };
        let up = [v(1.0, 4e-6), v(2.0, -7e-6), v(2.0, 5.0), v(1.0, 5.0)];
        let moved = onto(&polygon(&up));
        assert_eq!(corners(&moved), [v(1.0, 0.0), v(2.0, 0.0), up[2], up[3]]);
        for as_is in [
            [v(1.0, 3e-5), v(2.0, -3e-5), v(2.0, 5.0), v(1.0, 5.0)],
            [v(1.0, 0.0), v(2.0, 5e-10), v(2.0, 5.0), v(1.0, 5.0)],
            [v(11.0, 4e-6), v(12.0, 4e-6), v(12.0, 5.0), v(11.0, 5.0)],
        ] {
            assert_eq!(onto(&polygon(&as_is)), polygon(&as_is));
        }
        // A side from one side of the line to the other, 2e-5 long: moved, it would be nothing.
        let short = polygon(&[v(1.0, 1e-5), v(1.0, -1e-5), v(2.0, -5.0), v(2.0, 5.0)]);
        assert_eq!(onto(&short), short);
        // A curve beside a line, as a cut's outline has where it leaves a bend: only its end moves.
        let (p0, p1, p2, p3) = (v(1.0, 4e-6), v(1.0, -0.1), v(1.1, -0.2), v(1.2, -0.3));
        let curved = [
            Seg2::Cubic { p0, p1, p2, p3 },
            line(p3, v(5.0, 5.0)),
            line(v(5.0, 5.0), p0),
        ];
        let want = Seg2::Cubic {
            p0: v(1.0, 0.0),
            p1,
            p2,
            p3,
        };
        assert_eq!(onto(&curved).first(), Some(&want));
        // An arc keeps its circle.
        let start = crate::det::atan2(-0.6 + 1e-6, 0.8);
        let arc = Seg2::Arc {
            center: v(3.0, 0.6),
            radius: 1.0,
            start,
            sweep: 1.0,
        };
        let (from, to) = (seg_start(&arc), seg_end(&arc));
        let beside = [arc, line(to, v(3.0, 5.0)), line(v(3.0, 5.0), from)];
        let moved = onto(&beside);
        assert!(corners(&moved)[0].dist(v(3.8, 0.0)) < 1e-12, "{moved:?}");
        assert!(
            seg_end(&moved[2]).dist(v(3.8, 0.0)) < 1e-12 && seg_end(&moved[0]).dist(to) < 1e-12,
            "{moved:?}"
        );
    }

    /// A short arc lying wholly a hair past the line (tangency-labs/solidcore#3598): moving
    /// either end onto the line where its circle meets it turns the arc back, and moving both
    /// shrinks it to nothing, so both ends stay as drawn. The same loop with one end past and
    /// the other before the line still has that end moved.
    #[test]
    fn a_short_arc_past_the_line_keeps_its_ends() {
        use crate::vec_geom::Vec2Geom;
        let (o, x) = (Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0));
        let top = Vec2::new(0.0, 1.0);
        let lp = |start: f64, sweep: f64| {
            let arc = Seg2::Arc {
                center: o,
                radius: 1.0,
                start,
                sweep,
            };
            let line = |a, b| Seg2::Line { a, b };
            vec![arc, line(seg_end(&arc), top), line(top, seg_start(&arc))]
        };
        let short = lp(-4e-5, 3e-5);
        assert_eq!(loop_ends_onto_line(&short, o, x, 1e-4, 1e-9), short);
        let crossing = lp(-4e-5, 0.5);
        let moved = loop_ends_onto_line(&crossing, o, x, 1e-4, 1e-9);
        let Some(Seg2::Arc { start, sweep, .. }) = moved.first().copied() else {
            panic!("{moved:?}");
        };
        assert!(
            start.abs() < 1e-12 && (sweep - 0.5).abs() < 1e-4,
            "{moved:?}"
        );
        assert!(
            seg_start(&moved[0]).dist(seg_end(&moved[2])) < 1e-12,
            "{moved:?}"
        );
    }

    /// Along the 10 long segment from (0, 0) to (0, 10), a point is beside it from y = -1 to
    /// y = 11 (a tenth of its length past each end), whatever its x; past that it is past the end
    /// it is nearer. Coinciding ends have no beside and no past.
    #[test]
    fn a_point_beside_a_segment_or_past_one_of_its_ends() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(0.0, 10.0));
        for y in [-1.0, 0.0, 5.0, 10.0, 11.0] {
            assert_eq!(
                end_passed(a, b, Vec2::new(-30.0, y)),
                None,
                "beside at y = {y}"
            );
        }
        assert_eq!(end_passed(a, b, Vec2::new(3.0, -1.5)), Some(a));
        assert_eq!(end_passed(a, b, Vec2::new(-3.0, 11.5)), Some(b));
        assert_eq!(end_passed(a, a, Vec2::new(0.0, 50.0)), None);
    }

    /// From a line along y = -10, the far half of the circle of radius 5 at the origin is its
    /// upper half; a click on its side, or a hair past it, is on the near half, and a line
    /// through the centre has no far half.
    #[test]
    fn the_far_half_of_a_circle_from_a_line() {
        let (a, b, o) = (
            Vec2::new(-20.0, -10.0),
            Vec2::new(20.0, -10.0),
            Vec2::new(0.0, 0.0),
        );
        assert!(far_half_from_line(o, 5.0, a, b, Vec2::new(0.0, 5.0)));
        assert!(!far_half_from_line(o, 5.0, a, b, Vec2::new(0.0, -5.0)));
        assert!(!far_half_from_line(o, 5.0, a, b, Vec2::new(5.0, 0.0)));
        assert!(!far_half_from_line(o, 5.0, a, b, Vec2::new(5.0, 0.1)));
        assert!(!far_half_from_line(
            o,
            5.0,
            Vec2::new(-1.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 5.0)
        ));
        assert!(!far_half_from_line(o, 5.0, a, a, Vec2::new(0.0, 5.0)));
    }

    /// Far from the origin the side is told by the circle's own size: a centre 0.0005 above the
    /// line at x = 1e6 still has a far half, as it does at x = 0.
    #[test]
    fn the_far_half_does_not_depend_on_where_the_sketch_is() {
        for x in [0.0, 1.0e6] {
            let (a, b) = (Vec2::new(x - 10.0, 0.0), Vec2::new(x + 10.0, 0.0));
            assert!(
                far_half_from_line(Vec2::new(x, 0.0005), 1.0, a, b, Vec2::new(x, 1.0005)),
                "{x}"
            );
        }
    }

    /// Circles of radius 5 at the origin and 3 at (20, 0): each one's far half faces away from
    /// the other. Concentric circles, and one inside the other, have none.
    #[test]
    fn the_far_half_of_a_circle_from_another() {
        let (o, p) = (Vec2::new(0.0, 0.0), Vec2::new(20.0, 0.0));
        assert!(far_half_from_circle(o, 5.0, p, 3.0, Vec2::new(-5.0, 0.0)));
        assert!(!far_half_from_circle(o, 5.0, p, 3.0, Vec2::new(5.0, 0.0)));
        assert!(far_half_from_circle(p, 3.0, o, 5.0, Vec2::new(23.0, 0.0)));
        assert!(!far_half_from_circle(o, 5.0, p, 3.0, Vec2::new(0.0, -5.0)));
        assert!(!far_half_from_circle(o, 5.0, o, 8.0, Vec2::new(-5.0, 0.0)));
        assert!(!far_half_from_circle(
            o,
            1.0,
            Vec2::new(2.0, 0.0),
            10.0,
            Vec2::new(-1.0, 0.0)
        ));
    }

    /// (1, 2) and (4, 6) are 5 apart, 3 apart along x and 4 along y; measured back from (4, 6)
    /// the direction turns to face (1, 2). Level points measure along +x, coinciding points 0.
    #[test]
    fn how_far_apart_two_points_are_along_an_axis() {
        let (a, b) = (Vec2::new(1.0, 2.0), Vec2::new(4.0, 6.0));
        let (d, u) = apart_along(a, b, None);
        assert!((d - 5.0).abs() < 1e-12 && (u.x - 0.6).abs() < 1e-15 && (u.y - 0.8).abs() < 1e-15);
        assert_eq!(apart_along(a, b, Some(Vec2::X)), (3.0, Vec2::X));
        assert_eq!(apart_along(a, b, Some(Vec2::Y)), (4.0, Vec2::Y));
        assert_eq!(apart_along(b, a, Some(Vec2::X)), (3.0, -Vec2::X));
        assert_eq!(
            apart_along(a, Vec2::new(1.0, 9.0), Some(Vec2::X)),
            (0.0, Vec2::X)
        );
        assert_eq!(apart_along(a, a, None), (0.0, Vec2::X));
    }

    /// A circle at (0, 0), the other at (4, 20): along x the other lies to the right, so a
    /// click right of the centre is the near (rightmost) edge, left of it the far one.
    #[test]
    fn the_side_of_a_click_along_an_axis_picks_the_far_edge() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(4.0, 20.0));
        assert_eq!(
            far_side_along(a, b, Vec2::new(5.0, 0.0), Vec2::X),
            Some(false)
        );
        assert_eq!(
            far_side_along(a, b, Vec2::new(-5.0, 0.0), Vec2::X),
            Some(true)
        );
        // Seen from the other circle, the first lies to the left: its rightmost point is far.
        assert_eq!(
            far_side_along(b, a, Vec2::new(7.0, 20.0), Vec2::X),
            Some(true)
        );
        assert_eq!(
            far_side_along(b, a, Vec2::new(1.0, 20.0), Vec2::X),
            Some(false)
        );
        // Along y the other lies above.
        assert_eq!(
            far_side_along(a, b, Vec2::new(0.0, -5.0), Vec2::Y),
            Some(true)
        );
        // Centres one above the other, or a click straight above the centre: no side along x.
        assert_eq!(
            far_side_along(a, Vec2::new(0.0, 20.0), Vec2::new(5.0, 0.0), Vec2::X),
            None
        );
        assert_eq!(far_side_along(a, b, Vec2::new(0.0, 5.0), Vec2::X), None);
    }

    /// A circle of radius 5 at (3, 20) from the point (0, 0). Along the line to it, the near half
    /// faces down. Along x the point lies to the left: a click left of the centre is the near
    /// edge, right of it the far one, wherever up or down it is. A click straight above the
    /// centre has no side along x: the top faces away from the point.
    #[test]
    fn the_side_of_a_click_picks_a_circles_edge_from_a_point() {
        let (c, p) = (Vec2::new(3.0, 20.0), Vec2::new(0.0, 0.0));
        let far = |x: f64, y: f64, dir| far_edge_from_point(c, 5.0, p, Vec2::new(x, y), dir);
        assert!(!far(3.0, 15.0, None) && far(3.0, 25.0, None));
        assert!(!far(-2.0, 20.0, Some(Vec2::X)) && far(8.0, 20.0, Some(Vec2::X)));
        assert!(!far(-1.0, 23.0, Some(Vec2::X)) && far(7.0, 17.0, Some(Vec2::X)));
        assert!(!far(3.0, 15.0, Some(Vec2::Y)) && far(3.0, 25.0, Some(Vec2::Y)));
        assert!(far(3.0, 25.0, Some(Vec2::X)) && !far(3.0, 15.0, Some(Vec2::X)));
    }

    /// From 12 away, a circle of radius 5 is 7 away at its near edge and 17 at its far one; a
    /// point 2 from the centre is 3 within the near edge and 7 from the far one. Each distance
    /// gives back how far the point is from the centre. Between edge points: from (12, 0) to
    /// (5, 0) and (−5, 0); along y, level with the centre, to the highest and the lowest.
    #[test]
    fn the_distance_from_a_point_to_either_edge_of_a_circle() {
        for (apart, inside, far, gap) in [
            (12.0, false, false, 7.0),
            (12.0, false, true, 17.0),
            (2.0, true, false, 3.0),
            (2.0, false, true, 7.0),
        ] {
            assert_eq!(circle_edge_gap(apart, 5.0, inside, far), gap);
            assert_eq!(apart_for_circle_edge_gap(gap, 5.0, inside, far), apart);
        }
        assert!(apart_for_circle_edge_gap(3.0, 5.0, false, true) < 0.0);
        let (o, p) = (Vec2::new(0.0, 0.0), Vec2::new(12.0, 0.0));
        let edge = |far, dir| circle_edge_from_point(o, 5.0, p, far, dir).0;
        assert_eq!(edge(false, None), Vec2::new(5.0, 0.0));
        assert_eq!(edge(true, None), Vec2::new(-5.0, 0.0));
        assert_eq!(edge(false, Some(Vec2::Y)), Vec2::new(0.0, 5.0));
        assert_eq!(edge(true, Some(Vec2::Y)), Vec2::new(0.0, -5.0));
    }

    /// An arc centred at the origin from (5, 0), the point straight above. Within the near edge
    /// along x the distance is radius − offset: moving the centre right shortens the radius and
    /// opens the offset, 2 less for each 1, so the point opens to the left. The far edge,
    /// radius + offset, opens to the right. A circle's radius does not follow its centre.
    #[test]
    fn an_arcs_distance_opens_the_way_its_radius_helps() {
        let (o, start) = (Vec2::new(0.0, 0.0), Some(Vec2::new(5.0, 0.0)));
        let (x, none) = (Vec2::X, Vec2::new(0.0, 0.0));
        assert_eq!(circle_edge_gap_opening(o, start, x, true, false), (x, x));
        assert_eq!(circle_edge_gap_opening(o, start, x, false, true), (x, x));
        assert_eq!(circle_edge_gap_opening(o, start, x, false, false), (-x, -x));
        assert_eq!(circle_edge_gap_opening(o, None, x, true, false), (-x, none));
        assert_eq!(circle_edge_gap_opening(o, None, x, false, true), (x, none));
    }

    /// From a point inside the circle, (2, 0) in a radius of 5 at the origin, the far edge is
    /// across the centre. From the centre itself no half faces away. Straight below the centre,
    /// the point counts as towards +x along x: the leftmost point is the far edge.
    #[test]
    fn a_circles_far_edge_from_a_point_inside_or_level_with_it() {
        let o = Vec2::new(0.0, 0.0);
        let far = |p: Vec2, at: Vec2, dir| far_edge_from_point(o, 5.0, p, at, dir);
        let (left, right) = (Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0));
        assert!(far(Vec2::new(2.0, 0.0), left, None) && !far(Vec2::new(2.0, 0.0), right, None));
        assert!(!far(o, left, None) && !far(o, right, None));
        let below = Vec2::new(0.0, -20.0);
        assert!(far(below, left, Some(Vec2::X)) && !far(below, right, Some(Vec2::X)));
    }

    /// Along x, of (3, 0), (-2, 5), (7, 1) and (-2, -4) the first farthest back is (-2, 5) and
    /// the farthest forward (7, 1); no points have no reach.
    #[test]
    fn the_reach_of_points_along_a_direction() {
        let points = [
            Vec2::new(3.0, 0.0),
            Vec2::new(-2.0, 5.0),
            Vec2::new(7.0, 1.0),
            Vec2::new(-2.0, -4.0),
        ];
        assert_eq!(
            extent_along(&points, Vec2::X),
            Some((Vec2::new(-2.0, 5.0), Vec2::new(7.0, 1.0)))
        );
        assert_eq!(
            extent_along(&points, Vec2::Y),
            Some((Vec2::new(-2.0, -4.0), Vec2::new(-2.0, 5.0)))
        );
        assert_eq!(extent_along(&[], Vec2::X), None);
    }

    /// A line from (1, 2) to (4, 6) runs along (0.6, 0.8); (5, 5) reaches 7 along it, and a
    /// gradient across it (-0.8, 0.6) none. Two coinciding points give no direction.
    #[test]
    fn a_lines_direction_and_how_far_a_gradient_reaches_along_it() {
        let d = line_direction(Vec2::new(1.0, 2.0), Vec2::new(4.0, 6.0)).unwrap();
        assert!(
            (d.x - 0.6).abs() < 1e-15 && (d.y - 0.8).abs() < 1e-15,
            "{d:?}"
        );
        assert!((along(Vec2::new(5.0, 5.0), d) - 7.0).abs() < 1e-12);
        assert!(along(Vec2::new(-0.8, 0.6), d).abs() < 1e-15);
        assert!(line_direction(Vec2::new(3.0, 3.0), Vec2::new(3.0, 3.0)).is_none());
        // Half of the gap of 5 between (1, 2) and (4, 6), along (0.6, 0.8).
        let to = slid_along(
            Vec2::new(1.0, 2.0),
            Vec2::new(4.0, 6.0),
            Vec2::new(10.0, 0.0),
        )
        .unwrap();
        assert!(
            (to.x - 11.5).abs() < 1e-12 && (to.y - 2.0).abs() < 1e-12,
            "{to:?}"
        );
        assert!(slid_along(Vec2::new(3.0, 3.0), Vec2::new(3.0, 3.0), Vec2::ZERO).is_none());
    }

    /// Every point `seg_point_at` computes, at 0…1 in 1/1000 steps, lies in `segs_reach` grown by
    /// 0, for each kind of segment, a partial arc of a huge start angle and coordinates near 1e12;
    /// a pad keeps that distance from the sides; no box for a point not finite, a conic of
    /// negative weight, no segment or an overflow.
    #[test]
    fn segs_reach_holds_every_point_of_the_segments() {
        let v = Vec2::new;
        let mut p = [Vec2::ZERO; MAX_BEZIER_CTRL];
        p[..5].copy_from_slice(&[
            v(4.0, 0.0),
            v(5.0, 2.0),
            v(2.0, 4.0),
            v(-1.0, 2.0),
            v(0.0, 0.0),
        ]);
        let o = v(1e12, -3e11);
        let segs = [
            Seg2::Line {
                a: v(0.1, 0.2),
                b: v(4.3, -0.7),
            },
            Seg2::Line {
                a: o,
                b: o + v(0.3, 0.1),
            },
            Seg2::Arc {
                center: v(2.0, 2.0),
                radius: 2.0,
                start: 0.3,
                sweep: 1.0,
            },
            Seg2::Arc {
                center: v(-5.0, 1.0),
                radius: -1.5,
                start: 1e15,
                sweep: -0.4,
            },
            Seg2::Cubic {
                p0: v(4.0, 0.0),
                p1: v(5.0, 3.0),
                p2: v(-1.0, 3.0),
                p3: v(0.0, 0.0),
            },
            Seg2::Conic {
                a: v(4.0, 0.0),
                apex: v(2.0, 3.0),
                b: v(0.0, 0.0),
                w: 0.7,
            },
            Seg2::Conic {
                a: o,
                apex: o + v(1.0, 9.0),
                b: o + v(2.0, 0.0),
                w: 30.0,
            },
            Seg2::Bezier { n: 4, p },
        ];
        for s in &segs {
            let (low, high) = segs_reach(std::slice::from_ref(s), 0.0).unwrap();
            for i in 0..=1000 {
                let q = seg_point_at(s, f64::from(i) / 1000.0);
                assert!(
                    q.x >= low.x && q.y >= low.y && q.x <= high.x && q.y <= high.y,
                    "{s:?} {i}"
                );
            }
        }
        let (low, high) = segs_reach(&segs[..1], 0.5).unwrap();
        assert!(low.x <= 0.1 - 0.5 && high.y >= 0.2 + 0.5);
        let nan = Seg2::Line {
            a: v(f64::NAN, 0.0),
            b: v(1.0, 0.0),
        };
        let negative = Seg2::Conic {
            a: v(4.0, 0.0),
            apex: v(2.0, 3.0),
            b: v(0.0, 0.0),
            w: -0.5,
        };
        let huge = Seg2::Line {
            a: v(f64::MAX, 0.0),
            b: v(1.0, 0.0),
        };
        assert_eq!(segs_reach(&[segs[0], nan], 0.0), None);
        assert_eq!(segs_reach(&[negative], 0.0), None);
        assert_eq!(segs_reach(&[], 0.0), None);
        assert_eq!(segs_reach(&[huge], 0.0), None);
        assert_eq!(segs_reach(&segs[..1], f64::NAN), None);
    }

    /// A zigzag cubic span from (0, -10) to (10, 10) reaches only 0 <= x <= 10: a short line at
    /// x = 1000 inside its height cannot meet it, nor one far above it; a line across it can, so
    /// can one 0.5 past its hull's corner within 1, and a piece without a box rules nothing out.
    #[test]
    fn segs_may_meet_rules_out_only_pieces_whose_boxes_are_apart() {
        let v = Vec2::new;
        let span = Seg2::Cubic {
            p0: v(0.0, -10.0),
            p1: v(3.0, -10.0),
            p2: v(7.0, 10.0),
            p3: v(10.0, 10.0),
        };
        let line = |a: Vec2, b: Vec2| Seg2::Line { a, b };
        assert!(!segs_may_meet(
            &span,
            &line(v(1000.0, 3.0), v(1002.0, 3.0)),
            1e-6
        ));
        assert!(!segs_may_meet(
            &span,
            &line(v(5.0, 100.0), v(7.0, 100.0)),
            1e-6
        ));
        assert!(segs_may_meet(
            &span,
            &line(v(5.0, -30.0), v(5.0, 30.0)),
            1e-6
        ));
        assert!(segs_may_meet(
            &span,
            &line(v(10.5, 10.5), v(12.0, 12.0)),
            1.0
        ));
        assert!(!segs_may_meet(
            &span,
            &line(v(10.5, 10.5), v(12.0, 12.0)),
            0.1
        ));
        let circle = Seg2::Arc {
            center: v(20.0, 0.0),
            radius: 9.0,
            start: 0.0,
            sweep: 1.0,
        };
        assert!(segs_may_meet(&span, &circle, 1.5));
        assert!(!segs_may_meet(&span, &circle, 0.5));
        let nan = line(v(f64::NAN, 0.0), v(1.0, 0.0));
        assert!(segs_may_meet(&span, &nan, 1e-6));
        assert!(segs_may_meet(&nan, &span, 1e-6));
        assert!(segs_may_meet(
            &span,
            &line(v(1000.0, 3.0), v(1002.0, 3.0)),
            f64::NAN
        ));
    }

    /// A plane at (1, 2, 3) with x along world y and y along world z: sketch (2, 5) is
    /// (1, 2 + 2, 3 + 5) = (1, 4, 8), and at weight 0.5 its homogeneous form is (0.5, 2, 4, 0.5).
    #[test]
    fn a_weighted_sketch_point_is_the_world_point_scaled_with_its_weight() {
        let p = Plane {
            origin: Vec3::new(1.0, 2.0, 3.0),
            x: Vec3::Y,
            y: Vec3::Z,
        };
        let q = Vec2::new(2.0, 5.0);
        assert_eq!(plane_to_world(&p, q), Vec3::new(1.0, 4.0, 8.0));
        assert_eq!(plane_to_world_weighted(&p, q, 0.5), [0.5, 2.0, 4.0, 0.5]);
        assert_eq!(plane_to_world_weighted(&p, q, 1.0), [1.0, 4.0, 8.0, 1.0]);
    }

    /// Turning the XY plane over keeps its origin and x axis and reverses y, so its normal
    /// x × y becomes -z and the sketch point (0, 1) lands at world (0, -1, 0).
    #[test]
    fn a_plane_turned_over_reverses_y_and_its_normal() {
        let t = plane_turned_over(&Plane::XY);
        assert_eq!(
            (t.origin, t.x, t.y),
            (Plane::XY.origin, Vec3::X, Vec3::new(0.0, -1.0, 0.0))
        );
        assert_eq!(plane_normal(&t), Vec3::new(0.0, 0.0, -1.0));
        assert_eq!(
            plane_to_world(&t, Vec2::new(0.0, 1.0)),
            Vec3::new(0.0, -1.0, 0.0)
        );
    }

    /// A box 4 by 1 cut into 4 by 1 cells, and one standing the other way.
    #[test]
    fn points_over_a_box_are_its_cells_middles() {
        let v = Vec2::new;
        let lying = points_over(v(1.0, 2.0), v(5.0, 3.0), (4, 1));
        assert_eq!(lying, [v(1.5, 2.5), v(2.5, 2.5), v(3.5, 2.5), v(4.5, 2.5)]);
        let standing = points_over(v(0.0, 0.0), v(1.0, 4.0), (2, 1));
        assert_eq!(standing, [v(0.5, 1.0), v(0.5, 3.0)]);
    }

    /// A typed width of 5 on an edge along the x axis lifts the cursor's foot at x = 4 to
    /// y = 5 above the edge and to y = -5 below it; a coinciding edge falls back to the x
    /// axis, so the cursor at (5, 4) seen from (2, 2) corners at (5, 7). The width reads the
    /// same signed distance across: 4 above an edge along the x axis, -3 right of one running
    /// up from (1, 2) to (1, 6).
    #[test]
    fn a_typed_width_corners_and_reads_across_the_first_edge() {
        let v = Vec2::new;
        assert_eq!(
            corner_at_width(v(0.0, 0.0), v(10.0, 0.0), v(4.0, 3.0), 5.0),
            v(4.0, 5.0)
        );
        assert_eq!(
            corner_at_width(v(0.0, 0.0), v(10.0, 0.0), v(4.0, -3.0), 5.0),
            v(4.0, -5.0)
        );
        assert_eq!(
            corner_at_width(v(2.0, 2.0), v(2.0, 2.0), v(5.0, 4.0), 5.0),
            v(5.0, 7.0)
        );
        assert_eq!(width_across(v(0.0, 0.0), v(10.0, 0.0), v(3.0, 4.0)), 4.0);
        assert_eq!(width_across(v(1.0, 2.0), v(1.0, 6.0), v(4.0, 2.0)), -3.0);
    }

    /// A line along +x copies 2 to its left at y = 2 and 2 to its right at y = -2; a copy cut
    /// from x = 1 to 3 runs along it, one cut from 3 to 1 (run over) or to a point does not.
    #[test]
    fn a_line_copy_lies_to_the_left_and_a_run_over_copy_runs_back() {
        let v = Vec2::new;
        assert_eq!(
            line_copy(v(0.0, 0.0), v(4.0, 0.0), 2.0),
            Some((v(0.0, 2.0), v(4.0, 2.0)))
        );
        assert_eq!(
            line_copy(v(0.0, 0.0), v(4.0, 0.0), -2.0),
            Some((v(0.0, -2.0), v(4.0, -2.0)))
        );
        assert_eq!(line_copy(v(1.0, 1.0), v(1.0, 1.0), 2.0), None);
        assert!(runs_along(
            v(1.0, 2.0),
            v(3.0, 2.0),
            v(0.0, 0.0),
            v(4.0, 0.0),
            1e-7
        ));
        assert!(!runs_along(
            v(3.0, 2.0),
            v(1.0, 2.0),
            v(0.0, 0.0),
            v(4.0, 0.0),
            1e-7
        ));
        assert!(!runs_along(
            v(3.0, 2.0),
            v(3.0, 2.0),
            v(0.0, 0.0),
            v(4.0, 0.0),
            1e-7
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
