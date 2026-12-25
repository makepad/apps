
    use super::*;

    /// `S(u, v) = (u - v, u^2, 0)` at its corner (0, 0), where `S_u = -S_v`: with `u = v` a
    /// curve leaves along y, and is `s` away at `u = v = sqrt(s)`.
    fn corner(u: f64, v: f64) -> Option<FoldedCorner> {
        let mut m = [[Vec3::ZERO; 3]; 3];
        m[1][0] = Vec3::new(1.0, 2.0 * u, 0.0);
        m[0][1] = Vec3::new(-1.0, 0.0, 0.0);
        m[2][0] = Vec3::new(0.0, 2.0, 0.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        folded_corner(&m, Point2::new(u, v), &domain)
    }

    #[test]
    fn a_curve_across_a_folded_corner_reaches_its_first_step() {
        let c = corner(0.0, 0.0).unwrap();
        assert!((c.normal - Vec3::Z).length() < 1e-15);
        let s = 1e-4;
        let into = c.uv_deriv(Vec3::Y, s).unwrap() * s;
        assert!((into - Vec2::new(0.01, 0.01)).length() < 1e-15, "{into:?}");
        // a curve that runs into the corner comes from inside
        let out = c.uv_deriv(-Vec3::Y, s).unwrap() * s;
        assert!((out + Vec2::new(0.01, 0.01)).length() < 1e-15, "{out:?}");
        // along the first derivatives: a regular crossing
        assert!(c.uv_deriv(Vec3::X, s).is_none());
    }

    #[test]
    fn only_a_corner_with_parallel_derivatives_is_folded() {
        assert!(corner(1e-3, 1e-3).is_none());
        // the corner the held direction leaves the domain at both ways
        assert!(corner(0.0, 1.0).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
