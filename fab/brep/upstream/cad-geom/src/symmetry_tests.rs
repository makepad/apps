
    use super::*;

    /// About z = 2, looked at from below: heights change sides, images do not.
    #[test]
    fn a_mirror_reflects_and_projects() {
        let plane =
            MirrorPlane::through(Vec3::new(7.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -3.0)).unwrap();
        assert_eq!((plane.normal(), plane.offset()), (-Vec3::Z, -2.0));
        let p = Vec3::new(1.0, 2.0, 5.0);
        assert_eq!(
            (plane.height(p), plane.reflect(p), plane.project(p)),
            (-3.0, Vec3::new(1.0, 2.0, -1.0), Vec3::new(1.0, 2.0, 2.0))
        );
        assert_eq!(
            (plane.reflect_vector(p), plane.along(p)),
            (Vec3::new(1.0, 2.0, -5.0), Some(Vec3::new(1.0, 2.0, 0.0)))
        );
        for v in [Vec3::Z, Vec3::new(1e-10, 0.0, 4.0), Vec3::X * f64::NAN] {
            assert_eq!(plane.along(v), None);
        }
        assert_eq!(MirrorPlane::new(Vec3::ZERO, 0.0), None);
        assert_eq!(MirrorPlane::new(Vec3::X, f64::NAN), None);
        assert_eq!(
            MirrorPlane::through(Vec3::new(f64::INFINITY, 0.0, 0.0), Vec3::X),
            None
        );
    }

    /// x + y = 2 scaled by 3 is x + y = 6; x = 1 under (2x, y, -z) is x = 2, still facing +X.
    #[test]
    fn a_plane_follows_a_linear_map() {
        let mapped = |normal, offset, map: fn(Vec3) -> Vec3| {
            let plane = MirrorPlane::new(normal, offset)?.mapped(map)?;
            Some((plane.normal(), plane.offset()))
        };
        let diagonal = Vec3::new(1.0, 1.0, 0.0) / 2.0_f64.sqrt();
        let (normal, offset) = mapped(diagonal, 2.0_f64.sqrt(), |v| v * 3.0).unwrap();
        assert!(normal.dist(diagonal) < 1e-15 && (offset - 18.0_f64.sqrt()).abs() < 1e-12);
        assert_eq!(
            mapped(Vec3::X, 1.0, |v| Vec3::new(2.0 * v.x, v.y, -v.z)),
            Some((Vec3::X, 2.0))
        );
        assert_eq!(mapped(Vec3::X, 1.0, |v| Vec3::new(v.x, 0.0, v.z)), None);
    }

    /// Quarter turns about the line x = 5, y = 0.
    #[test]
    fn a_circular_axis_turns_and_projects() {
        let axis =
            CircularAxis::new(Vec3::new(5.0, 0.0, 7.0), Vec3::new(0.0, 0.0, 2.0), 4).unwrap();
        assert_eq!(
            (axis.point(), axis.direction(), axis.sectors()),
            (Vec3::new(5.0, 0.0, 0.0), Vec3::Z, 4)
        );
        let map = SymmetryMap::Circular(axis);
        let p = Vec3::new(6.0, 0.0, 1.0);
        for (steps, turned) in [
            (1, Vec3::new(5.0, 1.0, 1.0)),
            (2, Vec3::new(4.0, 0.0, 1.0)),
            (7, Vec3::new(5.0, -1.0, 1.0)),
        ] {
            assert!(map.point(p, steps).dist(turned) < 1e-14, "{steps}");
        }
        assert_eq!((map.order(), map.point(p, 4)), (4, p));
        // (5, 1, 1) is one step on from p, (4, 0, 4) is two steps on from (6, 0, 4).
        let mean = map
            .mean([(1, Vec3::new(5.0, 1.0, 1.0)), (2, Vec3::new(4.0, 0.0, 4.0))])
            .unwrap();
        assert!(mean.dist(Vec3::new(6.0, 0.0, 2.5)) < 1e-14);
        assert_eq!(map.mean([]), None);
        assert!(
            map.vector(Vec3::new(1.0, 0.0, 3.0), 3)
                .dist(Vec3::new(0.0, -1.0, 3.0))
                < 1e-14
        );
        let q = Vec3::new(8.0, 4.0, -2.0);
        assert_eq!(
            (map.project(q), map.distance(q)),
            (Vec3::new(5.0, 0.0, -2.0), 5.0)
        );
        assert_eq!(
            (map.along(q), map.along(Vec3::X)),
            (Some(Vec3::new(0.0, 0.0, -2.0)), None)
        );
        let beside = CircularAxis::new(q, Vec3::Z, 4).unwrap();
        assert_eq!(axis.at(q), beside);
        let quarter = (axis.angle(map.point(p, 1)) - axis.angle(p)).rem_euclid(TAU);
        assert!((quarter - TAU / 4.0).abs() < 1e-14);
        for (point, direction, sectors) in [
            (Vec3::ZERO, Vec3::Z, 1),
            (Vec3::ZERO, Vec3::Z, 65),
            (Vec3::ZERO, Vec3::ZERO, 4),
        ] {
            assert_eq!(CircularAxis::new(point, direction, sectors), None);
        }
        assert_eq!(
            CircularAxis::new(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::Z, 4),
            None
        );
        let doubled = CircularAxis::new(Vec3::X * 10.0, Vec3::Z, 4).map(SymmetryMap::Circular);
        assert_eq!(
            (
                map.mapped(|v| v * 2.0),
                map.mapped(|v| Vec3::new(v.x, v.y, 0.0))
            ),
            (doubled, None)
        );
    }

    /// x = 2: a mirror returns after two steps, for points and displacements.
    #[test]
    fn a_mirror_is_a_map_of_order_two() {
        let plane = MirrorPlane::new(Vec3::X, 2.0).unwrap();
        let (map, p) = (SymmetryMap::Mirror(plane), Vec3::new(5.0, 1.0, 0.0));
        assert_eq!(
            (map.order(), map.distance(p), map.project(p)),
            (2, 3.0, Vec3::new(2.0, 1.0, 0.0))
        );
        assert_eq!(
            (map.point(p, 1), map.point(p, 2)),
            (Vec3::new(-1.0, 1.0, 0.0), p)
        );
        assert_eq!(
            (map.vector(p, 3), map.vector(p, 4)),
            (Vec3::new(-5.0, 1.0, 0.0), p)
        );
        assert_eq!(
            map.mapped(|v| v * 2.0),
            MirrorPlane::new(Vec3::X, 4.0).map(SymmetryMap::Mirror)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
