
    use super::{rail_from, ridge_outside, Plane};
    use crate::math::{Point3, Vec3};

    /// A 0.5 chamfer between the wall x = 0 (material at x > 0) and the top z = 0
    /// (material below): its plane through (0, 0, -0.5) and (0.5, 0, 0). Each rail is 0.5
    /// inside the other face. The faces meet in the line x = z = 0, 0.5 / √2 outside the
    /// chamfer; inset by d that ridge is at (d, -d) and the chamfer's plane has moved d, so
    /// the ridge stands 0.5 / √2 - d (√2 - 1) outside it: on it at d = 0.5 / (2 - √2), the
    /// distance at which the chamfer, 0.5 √2 wide and narrowing by 2 d tan 22.5°, closes.
    #[test]
    fn a_chamfers_ridge_reaches_its_inset_where_the_strip_closes() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let strip = Plane {
            origin: Point3::new(0.25, 3.0, -0.25),
            normal: Vec3::new(-s, 0.0, s),
        };
        let wall = Plane {
            origin: Point3::new(0.0, 1.0, -4.0),
            normal: Vec3::new(-1.0, 0.0, 0.0),
        };
        let top = Plane {
            origin: Point3::new(7.0, -2.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        for (near, far) in [(wall, top), (top, wall)] {
            let got = rail_from(strip, near, far).unwrap();
            assert!((got + 0.5).abs() < 1e-14, "{got}");
        }
        let closes = 0.5 / (2.0 - std::f64::consts::SQRT_2);
        for d in [0.0, 0.5, closes, 1.0, 2.0] {
            let want = 0.5 * s - d * (std::f64::consts::SQRT_2 - 1.0);
            for (n1, n2) in [(wall, top), (top, wall)] {
                let got = ridge_outside(strip, n1, n2, d).unwrap();
                assert!((got - want).abs() < 1e-14, "{d}: {got} {want}");
            }
        }
    }

    /// Between neighbours nearly parallel to each other the ridge is far outside the
    /// strip's inset while the rails' insets are still close: the strip z = 0 between the
    /// planes through (-1, 0, 0) and (1, 0, 0) with normals (-c, 0, s) and (c, 0, s),
    /// c = 9999 / 10001, s = 200 / 10001 (c² + s² = 1). Inset by d the neighbours are
    /// ∓c x + s z = c - d and meet at x = 0, z = (c - d) / s, which is
    /// (c - d (1 - s)) / s outside the strip's inset z = -d. At d = (c - τ / 4) / (1 - s)
    /// that is τ / (4 s) = 12.5025 τ, though each rail's inset is only τ / 2 from the other
    /// neighbour's: the strip is not eliminated there.
    #[test]
    fn a_ridge_far_outside_a_strip_between_nearly_parallel_faces_is_measured_as_such() {
        let (c, s) = (9999.0 / 10001.0, 200.0 / 10001.0);
        let strip = Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        let left = Plane {
            origin: Point3::new(-1.0, 0.0, 0.0),
            normal: Vec3::new(-c, 0.0, s),
        };
        let right = Plane {
            origin: Point3::new(1.0, 0.0, 0.0),
            normal: Vec3::new(c, 0.0, s),
        };
        let tau = 1e-6;
        let d = (c - tau / 4.0) / (1.0 - s);
        let got = ridge_outside(strip, left, right, d).unwrap();
        let want = tau / (4.0 * s);
        assert!((got - want).abs() < 1e-12, "{got} {want}");
        assert!(got > 12.0 * tau);
        // and it reaches the inset at d = c / (1 - s)
        let closed = ridge_outside(strip, left, right, c / (1.0 - s)).unwrap();
        assert!(closed.abs() < 1e-12, "{closed}");
    }

    /// A base between two flanks that lean towards each other is no chamfer of their wedge:
    /// the base y = 0 (material above, normal (0, -1, 0)) of a section 20 wide whose flanks
    /// rise through (∓10, 0) to (∓1, 10), normals (∓10, 9, 0) / √181. Then
    /// n = a n1 + b n2 needs 9 (a + b) / √181 = -1 with a = b: a = b = -√181 / 18, both
    /// negative, at every distance.
    #[test]
    fn a_base_between_flanks_leaning_together_is_no_strip_of_their_wedge() {
        let r = 181f64.sqrt();
        let base = Plane {
            origin: Point3::new(0.0, 0.0, 15.0),
            normal: Vec3::new(0.0, -1.0, 0.0),
        };
        let left = Plane {
            origin: Point3::new(-10.0, 0.0, 0.0),
            normal: Vec3::new(-10.0 / r, 9.0 / r, 0.0),
        };
        let right = Plane {
            origin: Point3::new(10.0, 0.0, 0.0),
            normal: Vec3::new(10.0 / r, 9.0 / r, 0.0),
        };
        for d in [0.0, 1.5, 3.0, 50.0] {
            assert!(ridge_outside(base, left, right, d).is_none(), "{d}");
            assert!(ridge_outside(base, right, left, d).is_none(), "{d}");
        }
        // each rail is 200 / √181 inside the other flank: both convex
        let inside = rail_from(base, left, right).unwrap();
        assert!((inside + 200.0 / r).abs() < 1e-12, "{inside}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
