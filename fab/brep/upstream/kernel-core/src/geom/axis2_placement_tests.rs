
    use super::*;
    use crate::error::SolidError;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-12
    }

    #[test]
    fn identity_and_init() {
        let mut p = Axis2Placement::new(Vec3::new(1.0, 2.0, 3.0), Vec3::Y, Vec3::Z);
        assert!(!p.is_identity(EFF_ZERO));
        p.init();
        assert!(p.is_identity(EFF_ZERO));
        assert_eq!(Axis2Placement::default(), Axis2Placement::IDENTITY);
        assert_eq!(p.z_axis(), Vec3::Z);
    }

    #[test]
    fn set_canonical_unitizes_and_orthogonalizes() {
        let mut p = Axis2Placement::IDENTITY;
        p.set_canonical(
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, 3.0, 0.0),
        )
        .unwrap();
        assert!(close(p.x_axis(), Vec3::X));
        assert!(close(p.y_axis(), Vec3::Y));
        assert!(close(p.z_axis(), Vec3::Z));
    }

    #[test]
    fn set_canonical_zero_axis_keeps_partial_state() {
        let mut p = Axis2Placement::IDENTITY;
        let o = Vec3::new(1.0, 1.0, 1.0);
        let r = p.set_canonical(o, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0));
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        assert_eq!(p.canonical(), (o, Vec3::Z, Vec3::new(0.0, 2.0, 0.0)));
    }

    #[test]
    fn step_canonical() {
        let mut p = Axis2Placement::IDENTITY;
        p.set_step_canonical(Vec3::ZERO, Vec3::Z, Vec3::new(1.0, 1.0, 0.5))
            .unwrap();
        let s = core::f64::consts::FRAC_1_SQRT_2;
        assert!(close(p.x_axis(), Vec3::new(s, s, 0.0)));
        assert!(close(p.z_axis(), Vec3::Z));
        assert!(p.set_step_canonical(Vec3::X, Vec3::ZERO, Vec3::X).is_err());
        assert!(close(p.origin(), Vec3::ZERO));
    }

    #[test]
    fn plane_constructor() {
        let p = Axis2Placement::from_plane(Vec3::new(0.0, 0.0, 2.0), -4.0);
        assert!(close(p.origin(), Vec3::new(0.0, 0.0, 2.0)));
        assert!(close(p.z_axis(), Vec3::Z));
        let bad = Axis2Placement::from_plane(Vec3::ZERO, 1.0);
        assert!(bad.x_axis().is_undef());
    }

    #[test]
    fn rotate_and_transform() {
        let mut p = Axis2Placement::IDENTITY;
        p.rotate_about_axis(core::f64::consts::FRAC_PI_2, Vec3::Z);
        assert!(close(p.transform_point(Vec3::X), Vec3::Y));
        assert!(close(p.transform_vector(Vec3::Y), -Vec3::X));
        p.translate(Vec3::new(1.0, 0.0, 0.0));
        let q = p.transform_axis2_placement(&p.invert());
        assert!(q.is_identity(1e-12));
        let inv = p.invert();
        assert!(close(
            inv.transform_point(p.transform_point(Vec3::new(3.0, 4.0, 5.0))),
            Vec3::new(3.0, 4.0, 5.0)
        ));
    }

    #[test]
    fn rotate_at_point_keeps_center() {
        let mut p = Axis2Placement::IDENTITY;
        let c = Vec3::new(-2.0, 0.0, 0.0);
        p.rotate_about_axis_at_point(0.7, c, Vec3::new(1.0, 1.0, 1.0));
        assert!(close(p.transform_point(c), c));
        // A zero axis rotates about X.
        let mut q = Axis2Placement::IDENTITY;
        q.rotate_about_axis(0.3, Vec3::ZERO);
        let mut r = Axis2Placement::IDENTITY;
        r.rotate_about_axis(0.3, Vec3::X);
        assert_eq!(q, r);
    }

    #[test]
    fn from_to_maps_frames() {
        let p = Axis2Placement::from_to(
            &Axis2Placement::new(Vec3::new(1.0, 0.0, 0.0), Vec3::X, Vec3::Y),
            &Axis2Placement::new(Vec3::new(0.0, 5.0, 0.0), Vec3::Y, -Vec3::X),
        );
        assert!(close(
            p.transform_point(Vec3::new(1.0, 0.0, 0.0)),
            Vec3::new(0.0, 5.0, 0.0)
        ));
        assert!(close(
            p.transform_point(Vec3::new(2.0, 0.0, 0.0)),
            Vec3::new(0.0, 6.0, 0.0)
        ));
    }

    #[test]
    fn matrices() {
        let mut p = Axis2Placement::new(Vec3::new(0.0, 0.0, 3.0), Vec3::X, Vec3::Y);
        let m = p.matrix();
        assert_eq!(m[2][3], 3.0);
        assert_eq!(m[3], [0.0, 0.0, 0.0, 1.0]);
        // Mirror about the plane z = 3 maps z -> 6 - z.
        let mm = p.mirror_matrix();
        assert!((mm[2][2] + 1.0).abs() < 1e-15);
        assert!((mm[2][3] - 6.0).abs() < 1e-15);
        p.rotate_about_axis(0.4, Vec3::new(1.0, 2.0, 3.0));
        let mm = p.mirror_matrix();
        let mm2 = mult_matrix(&mm, &mm);
        for (i, row) in mm2.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                let e = if i == j { 1.0 } else { 0.0 };
                assert!((v - e).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn approx_eq_and_coaxial() {
        let p = Axis2Placement::new(Vec3::new(1.0, 2.0, 3.0), Vec3::X, Vec3::Y);
        let mut q = p;
        assert!(p.approx_eq(&q));
        q.translate(Vec3::new(1e-14, 0.0, 0.0));
        assert!(p.approx_eq(&q));
        q.translate(Vec3::new(1e-6, 0.0, 0.0));
        assert!(!p.approx_eq(&q));
        let nan = Axis2Placement::new(Vec3::new(f64::NAN, 0.0, 0.0), Vec3::X, Vec3::Y);
        assert!(nan.approx_eq(&nan));
        let nan2 = nan;
        assert!(!nan.approx_eq(&nan2));
        assert!(!p.are_coaxial(&q, 1e-7, 1.0));
        assert!(p.are_coaxial(&q, 1e-5, 1.0));
        let r = Axis2Placement::new(Vec3::new(1.0, 2.0, 9.0), Vec3::Y, Vec3::X);
        assert!(p.are_coaxial(&r, 1e-9, 10.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
