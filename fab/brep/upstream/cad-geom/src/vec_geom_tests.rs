
    use super::*;

    /// The Z line through (1, 2, 3), seen by a ray along -Y from (5, 10, 7): the nearest point
    /// of the line is level with the ray, (1, 2, 7). Held to a reach of 2 it stops at (1, 2, 5).
    /// A ray along Z sees the line end on; so does one within the cosine limit of it.
    #[test]
    fn an_axis_line_meets_the_ray_where_the_two_pass_nearest() {
        let v = Vec3::new;
        let (through, z) = (v(1., 2., 3.), v(0., 0., 2.));
        let near = |o, d, reach| axis_line_nearest_ray(through, z, o, d, 0.999, reach);
        assert_eq!(
            near(v(5., 10., 7.), v(0., -3., 0.), 1e6),
            Some(v(1., 2., 7.))
        );
        assert_eq!(
            near(v(5., 10., 7.), v(0., -3., 0.), 2.),
            Some(v(1., 2., 5.))
        );
        assert_eq!(near(v(5., 10., 7.), v(0., 0., -1.), 1e6), None);
        assert_eq!(near(v(5., 10., 7.), v(0.01, 0., 1.), 1e6), None);
        assert_eq!(near(v(5., 10., 7.), v(0., 0., 0.), 1e6), None);
        assert_eq!(near(v(f64::NAN, 10., 7.), v(0., -1., 0.), 1e6), None);
    }

    #[test]
    fn a_polyline_breaks_only_where_it_enters_the_padded_rectangle() {
        let p = Vec2::new;
        let rect = [p(-2., -1.), p(2., -1.), p(2., 1.), p(-2., 1.)];
        let outside = |line: &[Vec2]| polyline_outside_rect(line, rect, 1.);
        assert_eq!(
            outside(&[p(-6., 0.), p(-5., 0.), p(5., 0.), p(6., 0.)]),
            vec![
                vec![p(-6., 0.), p(-5., 0.), p(-3., 0.)],
                vec![p(3., 0.), p(5., 0.), p(6., 0.)]
            ]
        );
        let along = [p(-4., 2.), p(4., 2.)];
        assert_eq!(outside(&along), vec![along.to_vec()]);
        assert!(outside(&[p(0., 0.), p(2., 1.)]).is_empty());
        // Rotate the sides into a 3-4-5 frame. Each end lies within the
        // axis-aligned bounds of the padded rectangle, but clear of its sides.
        let u = p(0.6, 0.8);
        let v = u.perp();
        let tilted = rect.map(|q| u * q.x + v * q.y);
        let runs = polyline_outside_rect(&[v * 3., Vec2::ZERO, -v * 3.], tilted, 1.);
        assert_eq!(runs.len(), 2);
        assert!(runs[0][1].dist(v * 2.) < 1e-12 && runs[1][0].dist(-v * 2.) < 1e-12);
    }

    /// A point 3 off the z axis is 3 from it whatever the direction's length, and a direction of
    /// no length leaves the start as the foot.
    #[test]
    fn a_point_is_as_far_from_a_line_as_its_foot() {
        let p = Vec3::new(3.0, 0.0, 7.0);
        assert_eq!(line_point_distance(Vec3::ZERO, Vec3::Z, p), 3.0);
        assert_eq!(
            line_point_distance(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0), p),
            3.0
        );
        assert_eq!(
            line_point_distance(Vec3::ZERO, Vec3::ZERO, p),
            p.distance(Vec3::ZERO)
        );
        assert_eq!(
            line_point_distance(Vec3::ZERO, Vec3::new(0.0, 0.0, 1e-13), p),
            p.distance(Vec3::ZERO)
        );
        assert!(line_point_distance(Vec3::ZERO, Vec3::Z, Vec3::new(f64::NAN, 0.0, 0.0)).is_nan());
    }

    /// The box 1..3 by -1..1 by 0..2 reaches from 0 to 6 along (1, 1, 1) from the origin
    /// (x: 1..3, y: -1..1, z: 0..2), and along (-1, 0, 0) from -3 to -1.
    #[test]
    fn a_box_reaches_along_a_direction() {
        let (min, max) = (Vec3::new(1.0, -1.0, 0.0), Vec3::new(3.0, 1.0, 2.0));
        assert_eq!(
            span_along(min, max, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0)),
            [0.0, 6.0]
        );
        assert_eq!(
            span_along(min, max, Vec3::ZERO, Vec3::new(-1.0, 0.0, 0.0)),
            [-3.0, -1.0]
        );
        assert_eq!(
            span_along(min, max, Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            [0.0, 2.0]
        );
    }

    /// A direction is taken from a length above the given minimum only, by dividing each component.
    #[test]
    fn a_direction_needs_a_length_above_the_minimum() {
        let tiny = Vec2::new(0.0, 1e-10);
        assert_eq!(tiny.unit_above(1e-12), Some(Vec2::new(0.0, 1.0)));
        assert_eq!(tiny.unit_above(EPS), None);
        assert_eq!(
            Vec2::new(3.0, 4.0).unit_above(0.0),
            Some(Vec2::new(0.6, 0.8))
        );
        assert_eq!(Vec2::new(0.0, 0.0).unit_above(0.0), None);
        assert_eq!(Vec2::new(f64::NAN, 1.0).unit_above(0.0), None);
        assert_eq!(Vec2::new(f64::INFINITY, 1.0).unit_above(0.0), None);
    }

    /// The reciprocal form rounds as `3 * (1 / 5)`, one bit from the divide `3 / 5`; zero and
    /// numbers that are not finite have no direction.
    #[test]
    fn a_reciprocal_direction_scales_by_one_over_the_length() {
        let u = Vec3::new(3.0, 4.0, 0.0).unit_by_reciprocal();
        assert_eq!(
            u,
            Some(Vec3::new(3.0 * (1.0 / 5.0), 4.0 * (1.0 / 5.0), 0.0))
        );
        assert_ne!(u.map(|v| v.x), Some(3.0 / 5.0));
        assert_eq!(Vec3::ZERO.unit_by_reciprocal(), None);
        assert_eq!(Vec3::new(f64::NAN, 0.0, 0.0).unit_by_reciprocal(), None);
    }

    /// The angle between two directions is the same whichever way round they are given.
    #[test]
    fn the_angle_between_directions_has_no_sign() {
        let (a, b) = (Vec2::new(1.0, 0.0), Vec2::new(0.0, -2.0));
        assert_eq!(a.angle_between(b), std::f64::consts::FRAC_PI_2);
        assert_eq!(b.angle_between(a), std::f64::consts::FRAC_PI_2);
        assert_eq!(a.angle_between(Vec2::new(-3.0, 0.0)), std::f64::consts::PI);
        assert_eq!(a.angle_between(Vec2::new(5.0, 0.0)), 0.0);
    }

    /// Text along a line reads from below or from the right whichever end the line starts at:
    /// rightwards, upwards, and a (3, 4) slant as (0.6, 0.8); a line of no length has no way.
    #[test]
    fn text_along_a_line_reads_from_below_or_from_the_right() {
        let (o, right, up) = (
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 10.0),
        );
        assert_eq!(reading_way(o, right), Some(Vec2::new(1.0, 0.0)));
        assert_eq!(
            reading_way(right, o),
            Some(Vec2::new(1.0, 0.0)),
            "a line drawn leftwards reads left to right"
        );
        assert_eq!(reading_way(o, up), Some(Vec2::new(0.0, 1.0)));
        assert_eq!(
            reading_way(up, o),
            Some(Vec2::new(0.0, 1.0)),
            "a line drawn downwards reads upwards"
        );
        let slanted = reading_way(Vec2::new(3.0, 4.0), o);
        assert!(
            slanted.is_some_and(|w| (w - Vec2::new(0.6, 0.8)).length() < 1e-12),
            "{slanted:?}"
        );
        assert_eq!(
            reading_way(Vec2::new(1.0, 1.0), Vec2::new(1.0, 1.0)),
            None,
            "no length, no direction"
        );
    }

    /// The nearest point is on the nearest piece of the nearest run, an end where the point is
    /// past it; runs without length and points that are not numbers give none.
    #[test]
    fn the_nearest_point_of_runs_of_points_is_on_the_nearest_piece() {
        let lines = [
            vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(10.0, 0.0),
                Vec2::new(10.0, 5.0),
            ],
            vec![Vec2::new(0.0, 20.0), Vec2::new(10.0, 20.0)],
        ];
        let near = |x: f64, y: f64| nearest_on_polylines(&lines, Vec2::new(x, y));
        assert_eq!(near(4.0, 3.0), Some(Vec2::new(4.0, 0.0)));
        assert_eq!(
            near(14.0, 3.0),
            Some(Vec2::new(10.0, 3.0)),
            "a later piece of a run"
        );
        assert_eq!(
            near(4.0, 16.0),
            Some(Vec2::new(4.0, 20.0)),
            "the nearer run"
        );
        assert_eq!(
            near(-6.0, 1.0),
            Some(Vec2::new(0.0, 0.0)),
            "past an end, the end"
        );
        assert_eq!(near(f64::NAN, 7.0), None);
        let point = Vec2::new(3.0, 3.0);
        let no_length = [vec![point, point], vec![point], Vec::new()];
        assert_eq!(nearest_on_polylines(&no_length, Vec2::new(4.0, 7.0)), None);
        assert_eq!(nearest_on_polylines(&[], Vec2::new(4.0, 7.0)), None);
    }

    /// `toward` keeps a direction that points from one point to the other, reverses one that points
    /// away, and keeps it for points level along it (within EPS).
    #[test]
    fn a_direction_turns_toward_the_other_point() {
        let v = Vec3::new;
        let dir = v(0., 1., 0.);
        assert_eq!(toward(dir, v(0., 0., 0.), v(5., 3., 0.)), dir);
        assert_eq!(toward(dir, v(0., 0., 0.), v(5., -3., 0.)), v(0., -1., 0.));
        assert_eq!(
            toward(dir, v(0., 0., 0.), v(5., -1e-10, 0.)),
            dir,
            "level within EPS"
        );
        assert_eq!(toward(dir, v(0., 2., 0.), v(9., 2., 4.)), dir);
    }

    /// A face is side on along a view square to its normal, and within the tolerance either way;
    /// one tipped past it, or facing the view, is not.
    #[test]
    fn a_face_square_to_the_view_is_side_on() {
        let v = Vec3::new;
        let view = v(0., 0., 1.);
        assert!(side_on(v(1., 0., 0.), view, 1e-6));
        assert!(side_on(v(1., 0., 1e-7), view, 1e-6));
        assert!(side_on(v(1., 0., -1e-7), view, 1e-6));
        assert!(!side_on(v(1., 0., 1e-5), view, 1e-6));
        assert!(!side_on(v(0., 0., -1.), view, 1e-6));
    }

    /// Points run along a stretch only as far as the stretch reaches: a span inside it, one past
    /// each end, one that misses it (negative), and none for no points or a stretch of no length.
    #[test]
    fn points_run_along_a_stretch_only_inside_it() {
        let v = Vec3::new;
        let (a, b) = (v(0., 0., 0.), v(10., 0., 0.));
        assert_eq!(run_along(a, b, &[v(2., 5., 0.), v(6., -1., 3.)]), Some(4.));
        assert_eq!(
            run_along(a, b, &[v(-3., 0., 0.), v(14., 0., 0.)]),
            Some(10.)
        );
        assert_eq!(
            run_along(b, a, &[v(8., 0., 0.), v(20., 0., 0.)]),
            Some(2.),
            "measured from start"
        );
        assert_eq!(
            run_along(a, b, &[v(12., 0., 0.), v(15., 0., 0.)]),
            Some(-2.)
        );
        assert_eq!(run_along(a, b, &[]), None);
        assert_eq!(run_along(a, a, &[v(1., 0., 0.)]), None);
    }

    /// A 100 by 60 rectangle: a vertical line through (40, 20) leaves it at y 0 and y 60, the
    /// stretch between them; a point outside reaches back to the far side; a horizontal line meets
    /// the two upright sides only, not the sides it runs along.
    #[test]
    fn a_line_through_a_point_spans_the_lines_it_meets() {
        let p = Vec2::new;
        let rectangle = [
            [p(0., 0.), p(100., 0.)],
            [p(100., 0.), p(100., 60.)],
            [p(100., 60.), p(0., 60.)],
            [p(0., 60.), p(0., 0.)],
        ];
        assert_eq!(
            span_through(&rectangle, p(40., 20.), p(0., 3.)),
            Some([p(40., 0.), p(40., 60.)])
        );
        assert_eq!(
            span_through(&rectangle, p(40., 80.), p(0., -1.)),
            Some([p(40., 80.), p(40., 0.)])
        );
        assert_eq!(
            span_through(&rectangle, p(40., 20.), p(1., 0.)),
            Some([p(0., 20.), p(100., 20.)])
        );
        assert_eq!(
            span_through(&rectangle, p(140., 20.), p(0., 1.)),
            Some([p(140., 20.), p(140., 20.)]),
            "it meets nothing"
        );
        assert_eq!(span_through(&rectangle, p(40., 20.), p(0., 0.)), None);
        assert_eq!(span_through(&rectangle, p(f64::NAN, 20.), p(0., 1.)), None);
    }

    /// From the middle of (0, 10) and (0, 30), points reach 20 below and 40 above along y; along
    /// x, 5 either way, scaled to a unit direction whatever the direction's length.
    #[test]
    fn points_reach_from_the_middle_each_way() {
        let p = Vec2::new;
        let points = [p(-5., 0.), p(5., 60.), p(0., 20.)];
        assert_eq!(
            reach_from_middle(&points, p(0., 10.), p(0., 30.), p(0., 2.)),
            Some([-20., 40.])
        );
        assert_eq!(
            reach_from_middle(&points, p(0., 10.), p(0., 30.), p(-1., 0.)),
            Some([-5., 5.])
        );
        assert_eq!(
            reach_from_middle(&[], p(0., 10.), p(0., 30.), p(0., 1.)),
            Some([0., 0.])
        );
        assert_eq!(
            reach_from_middle(&points, p(0., 10.), p(0., 30.), p(0., 0.)),
            None
        );
    }

    #[test]
    fn point_toward_stops_at_its_length_and_stays_put_without_a_direction() {
        let p = |x, y| Vec2::new(x, y);
        assert_eq!(point_toward(p(1.0, 1.0), p(4.0, 5.0), 10.0), p(7.0, 9.0));
        assert_eq!(point_toward(p(1.0, 1.0), p(1.0, 1.0), 10.0), p(1.0, 1.0));
        assert_eq!(
            point_toward(p(1.0, 1.0), p(f64::NAN, 5.0), 10.0),
            p(1.0, 1.0)
        );
    }

    #[test]
    fn nearest_point_takes_the_first_of_the_nearest_and_skips_what_is_not_finite() {
        let pts = [
            (0, Vec3::new(3.0, 0.0, 0.0)),
            (1, Vec3::new(f64::NAN, 0.0, 0.0)),
            (2, Vec3::new(0.0, 1.0, 0.0)),
            (3, Vec3::new(0.0, -1.0, 0.0)),
        ];
        assert_eq!(nearest_point(pts, Vec3::ZERO), Some(2));
        assert_eq!(nearest_point(Vec::<(usize, Vec3)>::new(), Vec3::ZERO), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
