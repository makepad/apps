
    use super::*;

    #[test]
    fn closest_station_wraps_and_preserves_callback_failure() {
        let selected = closest(
            Vec3::new(0.3, 0.0, 0.0),
            [0.9, 0.5],
            |t| Ok::<_, &'static str>(Vec3::new(t, 0.0, 0.0)),
            |p| *p,
        )
        .unwrap();
        assert!(selected.distance(Vec3::new(0.3, 0.0, 0.0)) < 1e-9);
        let failed = closest(
            Vec3::ZERO,
            [0.0, 1.0],
            |_| Err::<Vec3, _>("missing source"),
            |p| *p,
        );
        assert_eq!(failed, Err("missing source"));
        assert_eq!(
            quadratic_extension(
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::ZERO
            )
            .unwrap(),
            Vec3::new(9.0, 0.0, 0.0)
        );
        assert!(
            quadratic_extension(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO).is_err()
        );
    }

    #[test]
    fn residual_measures_position_plane_angle_and_oriented_curvature() {
        let flat = SurfaceJet {
            point: Vec3::ZERO,
            du: Vec3::X,
            dv: Vec3::Y,
            duu: Vec3::ZERO,
            duv: Vec3::ZERO,
            dvv: Vec3::ZERO,
        };
        let target = Target {
            corner: false,
            point: Vec3::Z * 2.0,
            tangent: Vec3::X,
            normal: Vec3::Z,
            support: flat,
        };
        let curved = SurfaceJet {
            duu: Vec3::Z * 0.5,
            dvv: Vec3::Z * 0.25,
            ..flat
        };
        let [position, angle, curvature] = residual(curved, target, 2, 4.0).unwrap();
        assert_eq!(position, 2.0);
        assert_eq!(angle, 0.0);
        assert!((curvature - 0.3125_f64.sqrt() * 4.0).abs() < 1e-12);
        let tilted = SurfaceJet {
            dv: Vec3::Y + Vec3::Z,
            ..flat
        };
        assert!((residual(tilted, target, 1, 4.0).unwrap()[1] - 45.0).abs() < 1e-12);
        assert!(residual(
            SurfaceJet {
                dv: Vec3::X,
                ..flat
            },
            target,
            1,
            4.0
        )
        .is_err());
    }

    #[test]
    fn interior_curve_match_can_slide_along_its_tangent() {
        let jet = SurfaceJet {
            point: Vec3::ZERO,
            du: Vec3::X,
            dv: Vec3::Y,
            duu: Vec3::ZERO,
            duv: Vec3::ZERO,
            dvv: Vec3::ZERO,
        };
        let target = Target {
            corner: false,
            point: Vec3::new(9.0, 3.0, -2.0),
            tangent: Vec3::X,
            normal: Vec3::Z,
            support: jet,
        };
        let station = Station {
            across: [0.0, 1.0],
            differential: false,
            direction: 1.0,
            vertex: false,
        };
        let delta = step(
            std::iter::once((station, target, jet, jet)),
            &[vec![[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]]],
            None,
            0,
            0.01,
            3.0,
        )
        .unwrap();
        assert!(
            matches!(delta.as_slice(), [point] if point.distance(Vec3::new(0.0, 3.0, -2.0)) < 1e-10)
        );

        let station = Station {
            vertex: true,
            ..station
        };
        let mirror = MirrorColumns::new(vec![0], 0).unwrap();
        let incompatible = step(
            std::iter::once((station, target, jet, jet)),
            &[vec![[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]]],
            Some(&mirror),
            0,
            0.01,
            3.0,
        );
        assert!(incompatible.is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
