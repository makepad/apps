
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;

    fn bx(lo: [f64; 3], hi: [f64; 3]) -> Extent3d {
        Extent3d::from_points(
            Point3::new(lo[0], lo[1], lo[2]),
            Point3::new(hi[0], hi[1], hi[2]),
        )
    }

    /// The plane z = 1 over x in [-2, 3], y in [-1, 4] (scales 2 and 0.5 on the parameters).
    fn plane() -> Plane {
        Plane::new(
            Point3::new(0.0, 0.0, 1.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(2.0, 0.5),
            &Extent2d::from_bounds(-1.0, -2.0, 1.5, 8.0),
        )
    }

    #[test]
    fn the_margin_is_the_nearest_rectangle_side() {
        // a box inside: nearest is x = 3 against the corner at 2.5
        let m = plane().box_margin(&bx([-1.0, 0.0, -5.0], [2.5, 3.0, 7.0]));
        assert!((m.mid() - 0.5).abs() <= m.upper - m.lower + 1e-15);
        assert!(m.lower <= 0.5 && 0.5 <= m.upper);
        assert!(m.upper - m.lower < 1e-13);
        // a box out over y = -1 by 0.25
        let m = plane().box_margin(&bx([-1.0, -1.25, 0.0], [2.0, 3.0, 1.0]));
        assert!(m.lower <= -0.25 && -0.25 <= m.upper);
    }

    #[test]
    fn a_tilted_plane_measures_along_itself() {
        // the plane through the origin with X = (1, 1, 0)/sqrt2, Y = z, over [0, 1]^2 (unit
        // scales): the foot of (a, b, h) is ((a + b) / sqrt2, h)
        let r2 = 2f64.sqrt();
        let p = Plane::new(
            Point3::ZERO,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Z,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        let m = p.box_margin(&bx([0.1, 0.1, 0.2], [0.3, 0.3, 0.9]));
        let want = (0.2 / r2).min(1.0 - 0.6 / r2).min(0.2).min(1.0 - 0.9);
        assert!(m.lower <= want && want <= m.upper, "{m:?} {want}");
        // the rounding and the stored axes' defect (a few ulps)
        assert!(m.upper - m.lower < 1e-13, "{m:?}");
        // lower the box's top: the u sides come nearest
        let m = p.box_margin(&bx([0.05, 0.05, 0.4], [0.3, 0.3, 0.6]));
        let want = 0.1 / r2;
        assert!(m.lower <= want && want <= m.upper, "{m:?} {want}");
    }

    #[test]
    fn far_coordinates_widen_the_bound_not_the_value() {
        let p = Plane::new(
            Point3::new(1e6, 1e6, 0.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        );
        let m = p.box_margin(&bx(
            [1e6 - 1.0, 1e6 - 1.0, 0.0],
            [1e6 + 1.0, 1e6 + 1.0, 0.0],
        ));
        assert!(m.lower <= 9.0 && 9.0 <= m.upper);
        assert!(
            m.upper - m.lower > 1e-12 && m.upper - m.lower < 1e-7,
            "{m:?}"
        );
    }

    /// Axes only nearly square (REVIEW2's finding 6 case): the kernel keeps Y = (1e-13, 1, 0),
    /// orthogonalising only past its zero tolerance. The foot of (0, 1e6, 0) is at
    /// u = -1e-13 1e6 = -1e-7 in the axes' own coordinates, so the u-low margin is -1e-7; the
    /// enclosure holds it (the axes' defect taken in), where one of the dot products' rounding
    /// alone (about 1e-8) would not.
    #[test]
    fn nearly_square_axes_widen_the_enclosure_to_the_true_foot() {
        let p = Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::new(1e-13, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, -1e7, 10.0, 1e7),
        );
        let y = p.position().y_axis();
        assert!(y.x != 0.0, "{y:?}");
        let m = p.box_margin(&bx([0.0, 1e6, 0.0], [0.0, 1e6, 0.0]));
        assert!(m.lower <= -1e-7 && -1e-7 <= m.upper, "{m:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
