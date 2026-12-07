
    use super::*;

    #[test]
    fn support_hulls_preserve_half_space_and_contact_qualification() {
        let plane = HalfSpace::from_axes(Vec3::ZERO, Vec3::X, Vec3::Y);
        let controls = [
            [0., 0., -1., 1.],
            [1., 0., -1., 1.],
            [0., 1., 0., 1.],
            [1., 1., 0., 1.],
        ];
        let points = points(&controls).unwrap();
        let surface = EvalSurface::Nurbs {
            degree: [1, 1],
            knots: [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
            count: [2, 2],
            ctrl: controls.to_vec(),
            closed: [false; 2],
        };
        assert_eq!(maximum_height(&surface, &[], plane), Some(0.));
        assert!(inside(&points, &[plane], 0.));
        assert!(strictly_inside(&surface, &points, &[plane], 1e-9));
        assert!(!coplanar(&points, plane, 1e-9));
        assert!(!inside(
            &points,
            &[HalfSpace {
                normal: -plane.normal,
                ..plane
            }],
            1e-9
        ));
        let flat = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(1., 1., 0.)];
        assert!(coplanar(&flat, plane, 1e-9));
        assert!(!strictly_inside(&surface, &flat, &[plane], 1e-9));
    }

    #[test]
    fn support_hulls_refuse_invalid_controls_and_truncated_tensor() {
        assert!(points(&[]).is_none());
        assert!(points(&[[0., 0., 0., 0.]]).is_none());
        assert!(points(&[[f64::NAN, 0., 0., 1.]]).is_none());
        let surface = EvalSurface::Nurbs {
            degree: [1, 1],
            knots: [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
            count: [2, 2],
            ctrl: vec![],
            closed: [false; 2],
        };
        assert!(!strictly_inside(&surface, &[Vec3::ZERO], &[], 0.));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
