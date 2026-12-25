
    use super::*;

    /// #15108: the corner patch of a rounded box centred on `y = 0`, its pole one ulp-ish off
    /// the normal of its third side's plane. Every point of that side is a quarter turn from
    /// the pole; `angle(p, foot)` on the rounded `foot` gave pi and the patch was refused.
    #[test]
    fn a_pole_normal_to_the_third_side_is_a_quarter_turn_from_it() {
        let a = Vec3::new(0.0, 0.0, 3.0);
        let b = Vec3::new(-3.0, 0.0, 0.0);
        for p in [
            Vec3::new(0.0, 3.000_000_000_000_001_8, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(1e-15, 3.0, -2e-15),
        ] {
            let theta = farthest_from_pole(p, a, b);
            assert!((theta - 0.5 * PI).abs() <= 1e-14, "{p:?}: {theta}");
        }
    }

    /// A pole tilted a resolved amount off the normal: the closed form, pi/2 plus the tilt
    /// (the farthest point on the arc lies away from the tilt).
    #[test]
    fn a_tilted_pole_is_the_tilt_past_a_quarter_turn() {
        let a = Vec3::new(0.0, 0.0, 3.0);
        let b = Vec3::new(-3.0, 0.0, 0.0);
        for t in [1e-9_f64, 1e-6, 1e-3, 0.3] {
            // tilted towards (1, 0, -1): the farthest point is (-1, 0, 1) / sqrt 2, inside the arc
            let p = Vec3::new(
                det::sin(t) / 2f64.sqrt(),
                det::cos(t),
                -det::sin(t) / 2f64.sqrt(),
            ) * 3.0;
            let theta = farthest_from_pole(p, a, b);
            assert!((theta - (0.5 * PI + t)).abs() <= 1e-14, "{t}: {theta}");
        }
    }

    /// Real defects are still caught: a pole on the third side's great circle, across from a
    /// point of the side, is a half turn from it (the patch is refused: not under a half
    /// turn), and a pole whose farthest point is off the arc takes the arc's end.
    #[test]
    fn a_pole_on_the_third_sides_circle_is_still_a_half_turn() {
        let a = Vec3::new(1.0, 0.0, 0.0);
        let b = Vec3::new(0.0, 1.0, 0.0);
        let p = Vec3::new(-1.0, -1.0, 0.0);
        let theta = farthest_from_pole(p, a, b);
        assert!(theta >= PI, "{theta}");
        // its farthest point (1, -1, 0) / sqrt 2 is off the arc: the end a, 3/4 of a half turn
        let q = Vec3::new(-1.0, 1.0, 0.0);
        let theta = farthest_from_pole(q, a, b);
        assert!((theta - 0.75 * PI).abs() <= 1e-15, "{theta}");
    }

    /// The circle certificate in the ball's frame (solidcraft#32235) still refuses an iso off
    /// its plane. A half circle of radius 10 round `c` (two rational quarter arcs along u, their
    /// middle points of weight 1/sqrt 2), lofted along v from `z = c.z` to `c.z + 2`, so its
    /// u-iso at `v = 0.5` lies in the plane `z = c.z + 1`: certified at the origin and far out.
    /// Then the first arc's middle point on the `v = 0` row is raised by `d`, so the iso's sits
    /// `d / 2` off the plane: refused. By hand, the iso's ends and middle (10, 0, 1, 1),
    /// (0, 10, 1, 1), (-10, 0, 1, 1) in the ball's frame give the minors m012 = 200 and
    /// m013 = 200 (m023 = m123 = 0), so the raised point's determinant is -100 d w. The
    /// budget it is held to is under 6e-9 at the origin and under 1e-5 far out (the stored
    /// points' rounding, near 2e5 there), so d = 1e-8 at the origin and 1e-4 at both are past it
    /// a hundred times or more.
    #[test]
    fn an_iso_off_its_plane_is_still_refused_in_the_balls_frame() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Net;
        let half = |c: Vec3, d: f64| -> BSplineSurface {
            let h = std::f64::consts::FRAC_1_SQRT_2;
            let arc = [
                (10.0, 0.0, 1.0),
                (10.0, 10.0, h),
                (0.0, 10.0, 1.0),
                (-10.0, 10.0, h),
                (-10.0, 0.0, 1.0),
            ];
            let rows: Vec<Vec<CPoint>> = arc
                .iter()
                .enumerate()
                .map(|(i, &(x, y, w))| {
                    [0.0, 2.0]
                        .iter()
                        .enumerate()
                        .map(|(j, &z)| {
                            let z = if i == 1 && j == 0 { z + d } else { z };
                            CPoint::new((c.x + x) * w, (c.y + y) * w, (c.z + z) * w, w)
                        })
                        .collect()
                })
                .collect();
            let u = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
            let net = Net::new(rows, 2, 1, u, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
            BSplineSurface::from_gw_nurb(&net)
        };
        let middle = Point2::new(0.5, 0.5);
        let far = Vec3::new(100_000.0, -200_000.0, 50_000.0);
        for (c, raised) in [(Vec3::ZERO, &[1e-8, 1e-4][..]), (far, &[1e-4][..])] {
            let flat = certify_circle_local(&half(c, 0.0), BoxSide::UMin, middle, c);
            assert!(flat.is_ok(), "{c:?}: {flat:?}");
            for &d in raised {
                let off = certify_circle_local(&half(c, d), BoxSide::UMin, middle, c);
                assert!(off.is_err(), "{c:?}, raised {d}: certified");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
