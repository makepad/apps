
    use super::*;

    use crate::plane_geom::PlaneGeom;

    /// Directions within the slack of square are square; (1, 0, 0) and (1, 1e-6, 0)/|..| are not.
    #[test]
    fn directions_are_square_within_the_slack() {
        let x = Vec3::new(1.0, 0.0, 0.0);
        assert!(is_square_to(x, Vec3::new(0.0, 1.0, 0.0), 0.0));
        assert!(is_square_to(x, Vec3::new(1e-10, 1.0, 0.0), 1e-9));
        assert!(!is_square_to(x, Vec3::new(1e-8, 1.0, 0.0), 1e-9));
        assert!(!is_square_to(x, x, 1e-9));
    }

    /// A direction slanted out of the xy plane runs along its shadow there; one along the normal
    /// runs nowhere.
    #[test]
    fn a_direction_runs_in_a_plane_along_its_shadow() {
        let plane = Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let d = plane.dir_to_world(Vec2::new(3.0, 4.0)) + plane.normal() * 7.0;
        let run = direction_in_plane(&plane, d).unwrap();
        assert!(
            (run.x - 0.6).abs() < 1e-15 && (run.y - 0.8).abs() < 1e-15,
            "{run:?}"
        );
        assert_eq!(direction_in_plane(&plane, plane.normal() * 5.0), None);
    }

    /// Points round a circle about the z axis turn by a full turn each way they go, whatever the
    /// axis's height or the circle's radius; half a circle by half a turn; and points that go out
    /// and back across a quarter by nothing.
    #[test]
    fn a_run_of_points_turns_round_an_axis() {
        let (on_axis, axis, zero) = (
            Vec3::new(1.0, 2.0, -5.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let round = |from: f64, to: f64, n: u32| -> Vec<Vec3> {
            (0..=n)
                .map(|k| {
                    let a = from + (to - from) * f64::from(k) / f64::from(n);
                    Vec3::new(1.0 + 3.0 * a.det_cos(), 2.0 + 3.0 * a.det_sin(), 7.0)
                })
                .collect()
        };
        let once = winding_turn(&round(0.0, TAU, 16), on_axis, axis, zero);
        assert!((once - TAU).abs() < 1e-12, "{once}");
        let back = winding_turn(&round(TAU, 0.0, 16), on_axis, axis, zero);
        assert!((back + TAU).abs() < 1e-12, "{back}");
        let half = winding_turn(&round(1.0, 1.0 + PI, 8), on_axis, axis, zero);
        assert!((half - PI).abs() < 1e-12, "{half}");
        let mut there_and_back = round(0.0, 1.5, 4);
        there_and_back.extend(round(1.5, 0.0, 4));
        assert!(winding_turn(&there_and_back, on_axis, axis, zero).abs() < 1e-12);
        assert_eq!(
            winding_turn(&round(0.0, 1.0, 1)[..1], on_axis, axis, zero),
            0.0
        );
    }

    /// Points reach along an axis by their offsets along its unit direction, however long the
    /// axis is given.
    #[test]
    fn points_reach_along_an_axis() {
        let points = [
            Vec3::new(4.0, 9.0, 1.0),
            Vec3::new(-2.0, 0.0, 3.0),
            Vec3::new(0.0, -1.0, 2.5),
        ];
        let on_axis = Vec3::new(0.0, 0.0, 2.0);
        let span = span_along_axis(&points, on_axis, Vec3::new(0.0, 0.0, 10.0));
        assert_eq!(span, Some([-1.0, 1.0]));
        assert_eq!(
            span_along_axis(&points, on_axis, Vec3::new(-2.0, 0.0, 0.0)),
            Some([-4.0, 2.0])
        );
        assert_eq!(
            span_along_axis(&[], on_axis, Vec3::new(0.0, 0.0, 1.0)),
            None
        );
        assert_eq!(span_along_axis(&points, on_axis, Vec3::ZERO), None);
    }

    /// On a hole's wall about the z axis the normal out of the material points to the axis; on a
    /// boss's, away from it; a direction along the axis, or a point on it, points to it nowhere.
    #[test]
    fn a_direction_at_a_point_points_to_an_axis() {
        let (on_axis, axis) = (Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let wall = Vec3::new(4.0, 1.0, 6.0);
        let inward = Vec3::new(-1.0, 0.0, 0.0);
        assert!(points_to_axis(inward, wall, on_axis, axis, 1e-6));
        assert!(!points_to_axis(-inward, wall, on_axis, axis, 1e-6));
        assert!(!points_to_axis(axis, wall, on_axis, axis, 1e-6));
        // Barely past square: below the slack's cosine, not past it.
        let slanted = Vec3::new(-1e-7, 1.0, 0.0);
        assert!(!points_to_axis(slanted, wall, on_axis, axis, 1e-6));
        assert!(points_to_axis(slanted, wall, on_axis, axis, 1e-8));
        assert!(!points_to_axis(
            inward,
            Vec3::new(1.0, 1.0, 9.0),
            on_axis,
            axis,
            1e-6
        ));
    }

    /// A cone of half angle 45° with its apex at the origin about z, in the box -1..1 by -1..1 by
    /// -2..3: 3 wide on the half above the apex, 2 on the half below; a box all below the apex has
    /// none of the half above.
    #[test]
    fn a_cone_is_as_wide_as_the_box_reaches_along_its_half() {
        let (apex, axis, half) = (Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), PI / 4.0);
        let (min, max) = (Vec3::new(-1.0, -1.0, -2.0), Vec3::new(1.0, 1.0, 3.0));
        let up = cone_radius_within(apex, axis, half, Vec3::new(0.5, 0.0, 0.5), min, max);
        assert!((up - 3.0).abs() < 1e-15, "{up}");
        let down = cone_radius_within(apex, axis, half, Vec3::new(0.5, 0.0, -0.5), min, max);
        assert!((down - 2.0).abs() < 1e-15, "{down}");
        let below = Vec3::new(1.0, 1.0, -1.0);
        let none = cone_radius_within(apex, axis, half, Vec3::new(0.0, 0.5, 1.0), min, below);
        assert_eq!(none, 0.0);
    }

    /// The cone's width is the most over the box's corners of how far each is along the half,
    /// bit for bit, as a caller that took the corners one by one had it.
    #[test]
    fn a_cone_is_as_wide_as_its_farthest_box_corner() {
        let (apex, axis) = (Vec3::new(0.3, -1.7, 2.9), Vec3::new(0.6, 0.0, 0.8));
        let (min, max) = (Vec3::new(-3.1, -2.2, 0.4), Vec3::new(5.3, 1.9, 7.7));
        for on in [Vec3::new(4.0, 0.0, 6.0), Vec3::new(-4.0, 0.0, -6.0)] {
            let way = if (on - apex).dot(axis) >= 0.0 {
                axis
            } else {
                -axis
            };
            let corners = (0..8).map(|k| {
                Vec3::new(
                    [min.x, max.x][k & 1],
                    [min.y, max.y][(k >> 1) & 1],
                    [min.z, max.z][k >> 2],
                )
            });
            let far = corners.map(|c| (c - apex).dot(way)).fold(0.0, f64::max);
            let width = cone_radius_within(apex, axis, 0.3, on, min, max);
            assert_eq!(width.to_bits(), (far * 0.3_f64.det_tan()).to_bits());
        }
    }

    /// The box (0, 0, 0)..(2, 3, 6), diagonal 7, spans 10..16 along +z from z = -10, so the
    /// segment runs from 3 to 23 along it: z = -7 to 13.
    #[test]
    fn a_segment_runs_past_a_box_by_its_diagonal() {
        let on_axis = Vec3::new(5.0, 5.0, -10.0);
        let max = Vec3::new(2.0, 3.0, 6.0);
        assert_eq!(
            segment_past_box(on_axis, Vec3::new(0.0, 0.0, 2.0), Vec3::ZERO, max),
            Some((Vec3::new(5.0, 5.0, -7.0), Vec3::new(5.0, 5.0, 13.0)))
        );
        assert_eq!(segment_past_box(on_axis, Vec3::ZERO, Vec3::ZERO, max), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
