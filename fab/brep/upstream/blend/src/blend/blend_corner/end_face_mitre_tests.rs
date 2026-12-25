
    use super::*;
    use crate::math::{Vec2, Vec3};
    use crate::surface::plane::Plane;

    /// The plane through `origin` spanned by the unit vectors `x` and `y`, 20 each way.
    fn plane(origin: Point3, x: Vec3, y: Vec3) -> Surface {
        Surface::from(Plane::new(
            origin,
            x,
            y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0),
        ))
    }

    /// The planes x = 1, y = 2 and x + y + z = 6 meet in the one point (1, 2, 3); from the
    /// origin, which is on none of them, the solve finds it on all three.
    #[test]
    fn three_planes_meet_at_their_common_point() {
        let k = Kernel::default();
        let (ex, ey, ez) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let r = 0.5_f64.sqrt();
        let s = 6.0_f64.sqrt();
        let round0 = plane(Point3::new(1.0, 0.0, 0.0), ey, ez);
        let round1 = plane(Point3::new(0.0, 2.0, 0.0), ez, ex);
        let end = plane(
            Point3::new(2.0, 2.0, 2.0),
            Vec3::new(r, -r, 0.0),
            Vec3::new(1.0 / s, 1.0 / s, -2.0 / s),
        );
        let CommonPoint {
            point,
            uvs,
            domains,
        } = common_point(&k, &round0, &round1, &end, Point3::new(0.0, 0.0, 0.0), 1e-9)
            .unwrap()
            .unwrap();
        assert!(
            point.distance(Point3::new(1.0, 2.0, 3.0)) < 1e-12,
            "{point:?}"
        );
        // (1, 2, 3) is at (y, z) = (2, 3) on x = 1 and at (z, x) = (3, 1) on y = 2
        assert!(uvs[0].distance(Point2::new(2.0, 3.0)) < 1e-12, "{uvs:?}");
        assert!(uvs[1].distance(Point2::new(3.0, 1.0)) < 1e-12, "{uvs:?}");
        assert!(strictly_inside(&domains[0], uvs[0]) && strictly_inside(&domains[1], uvs[1]));
    }

    /// Two parallel planes have no common point with a third: none is found.
    #[test]
    fn parallel_rounds_have_no_common_point() {
        let k = Kernel::default();
        let (ex, ey, ez) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let round0 = plane(Point3::new(1.0, 0.0, 0.0), ey, ez);
        let round1 = plane(Point3::new(2.0, 0.0, 0.0), ey, ez);
        let end = plane(Point3::new(0.0, 0.0, 3.0), ex, ey);
        let found =
            common_point(&k, &round0, &round1, &end, Point3::new(0.0, 0.0, 0.0), 1e-9).unwrap();
        assert!(found.is_none());
    }

    /// SolidCraft #35929: a hexagonal hub's corner at the origin, its sides drafted by 2
    /// degrees both ways from z = 0, a round of 1 on the crease towards -x and one on the corner
    /// edge above. X is on the crease round's lower plane at 1 from both axes, on the
    /// body's side of the plane beyond it. Below the vertex by h the lower corner edge is at
    /// y = -m h, m = tan 2 / cos 30, and the corner round's axis at y = m h - 1 / (cos 30 cos 2):
    /// 1 apart, square to the axis, at h = (1 / (cos 30 cos 2) - sqrt(1 + m^2)) / (2 m). An edge
    /// shorter than that has no Q.
    #[test]
    fn the_wider_round_runs_on_past_a_hubs_crease_to_the_edge_below() {
        let (sin, cos) = det::sin_cos(crate::math::PI / 90.0);
        let c = det::sqrt(0.75);
        let m = sin / cos / c;
        let slant = det::sqrt(1.0 + m * m);
        let planes = CornerPlanes {
            common: Vec3::new(0.5 * cos, -c * cos, -sin),
            walls: [
                Vec3::new(0.5 * cos, -c * cos, sin),
                Vec3::new(-0.5 * cos, -c * cos, -sin),
            ],
            end: Vec3::new(-0.5 * cos, -c * cos, sin),
        };
        let crease = Vec3::new(-c, -0.5, 0.0);
        let corner = Vec3::new(0.0, -m / slant, 1.0 / slant);
        let sides = [
            Vec3::new(0.0, -m / slant, -1.0 / slant),
            Vec3::new(c, -0.5, 0.0),
        ];
        let apex = Point3::new(0.0, 0.0, 0.0);
        let of = |length: f64| {
            run_on_of(
                apex,
                &planes,
                [crease, corner],
                sides,
                [length, 10.0],
                1.0,
                1e-6,
            )
        };
        let h = (1.0 / (c * cos) - slant) / (2.0 * m);
        let run_on = of(4.0).unwrap();
        assert_eq!(run_on.left, 0);
        assert!(
            run_on.on_side_edge.distance(Point3::new(0.0, -m * h, -h)) < 1e-12,
            "{run_on:?}"
        );
        let x = run_on.crease_end;
        assert!(x.dot(planes.walls[0]).abs() < 1e-12, "{run_on:?}");
        assert!(x.dot(planes.end) > 0.0, "{run_on:?}");
        // the corner round's axis passes y = -1 / (cos 30 cos 2) at z = 0
        let axis = Point3::new(0.0, -1.0 / (c * cos), 0.0);
        assert!(((x - axis).cross(corner).length() - 1.0).abs() < 1e-12);
        assert!(((x - run_on.centre).length() - 1.0).abs() < 1e-12);
        assert!(run_on.reach > h);
        assert!(of(h).is_none());
    }

    /// Only this construction's refusals are noted in its words.
    #[test]
    fn only_this_mitres_steps_are_its_refusals() {
        let step = CornerStep::EndFaceMitreRailsRunOn;
        assert_eq!(refusal_of(&refused("blend::op", step)), Some(step));
        let other = unbuildable("blend::op", CornerStep::SweptNoTurn);
        assert_eq!(refusal_of(&other), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
