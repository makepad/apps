
    use super::*;

    /// `turned(a)` turns the frame about its normal from x towards y:
    /// x' = x·cos a + y·sin a, y' = y·cos a − x·sin a. On XY (x = X, y = Y, normal Z):
    /// a = 90° gives x' = Y, y' = −X; a = 30° gives x' = (√3/2, 1/2, 0), y' = (−1/2, √3/2, 0).
    /// The normal x' × y' = (x × y)(cos² a + sin² a) and the origin stay as they were, so the
    /// turned plane's local (1, 0) is the world point origin + x'.
    #[test]
    fn a_turned_plane_keeps_its_origin_and_normal_and_turns_x_towards_y() {
        let near = |a: Vec3, b: Vec3| {
            (a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12 && (a.z - b.z).abs() < 1e-12
        };
        let base = Plane {
            origin: Vec3::new(1.0, 2.0, 3.0),
            ..Plane::XY
        };
        let quarter = base.turned(std::f64::consts::FRAC_PI_2);
        assert!(near(quarter.x, Vec3::Y), "{:?}", quarter.x);
        assert!(
            near(quarter.y, Vec3::new(-1.0, 0.0, 0.0)),
            "{:?}",
            quarter.y
        );
        assert!(near(quarter.origin, base.origin) && near(quarter.normal(), Vec3::Z));
        let local = quarter.to_local(Vec3::new(1.0, 3.0, 3.0));
        assert!(
            (local.x - 1.0).abs() < 1e-12 && local.y.abs() < 1e-12,
            "{local:?}"
        );
        let h = 3f64.sqrt() / 2.0;
        let third = base.turned(std::f64::consts::FRAC_PI_6);
        assert!(near(third.x, Vec3::new(h, 0.5, 0.0)), "{:?}", third.x);
        assert!(near(third.y, Vec3::new(-0.5, h, 0.0)), "{:?}", third.y);
        assert!(near(third.normal(), Vec3::Z));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
