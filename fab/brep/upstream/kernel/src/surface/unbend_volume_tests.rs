
    use super::*;
    use crate::geom::solution_array::ObjectKind;
    use crate::math::PI;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Vol;

    impl SolutionObject for Vol {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Volume
        }
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-12
    }

    fn unbend(d: f64) -> UnbendVolume {
        UnbendVolume::from_members(d, 0.01)
    }

    #[test]
    fn simple_map_unrolls_arcs() {
        let u = unbend(2.0);
        // a quarter turn at radius 3
        let d = u.evaluate_simple(v(0.0, 3.0, 1.0), 0).unwrap();
        assert!(close(d[0], v(3.0, PI, 1.0)));
        let inv = u.inv_evaluate_guess_point_simple(d[0]);
        assert!(close(inv[0], v(0.0, 3.0, 1.0)));
        assert_eq!(u.evaluate_simple(v(1.0, 0.0, 0.0), 5).unwrap().len(), 216);
        assert!(u.evaluate_simple(v(1.0, 0.0, 0.0), 6).is_err());
    }

    #[test]
    fn simple_derivatives_match_differences() {
        let u = unbend(1.5);
        let p = v(0.7, -0.4, 0.9);
        let d = u.evaluate_simple(p, 3).unwrap();
        let h = 1e-6;
        let pos = |q: Vec3| u.evaluate_simple(q, 0).unwrap()[0];
        let du = (pos(p + v(h, 0.0, 0.0)) - pos(p - v(h, 0.0, 0.0))) / (2.0 * h);
        assert!((d[16] - du).length() < 1e-6);
        let dv = (pos(p + v(0.0, h, 0.0)) - pos(p - v(0.0, h, 0.0))) / (2.0 * h);
        assert!((d[4] - dv).length() < 1e-6);
        // Dv at n = 1 is index 2; its u derivative is Duv
        let first = |q: Vec3| u.evaluate_simple(q, 1).unwrap()[2];
        let duv = (first(p + v(h, 0.0, 0.0)) - first(p - v(h, 0.0, 0.0))) / (2.0 * h);
        assert!((d[20] - duv).length() < 1e-5);
    }

    #[test]
    fn create_repairs_input_and_evaluates_in_frame() {
        let vol = UnbendVolume::create(
            v(1.0, 2.0, 3.0),
            v(0.0, 0.0, 2.0),
            v(3.0, 0.0, 0.0),
            2.0,
            0.0,
        );
        let VolumeKind::Unbend(u) = vol.kind() else {
            panic!("not an unbend")
        };
        assert_eq!(u.singularity_tol(), ZONE_TOL_3D);
        assert_eq!(u.unbend_neutral_dist(), 2.0);
        assert!(close(vol.unbend_axis(), v(0.0, 0.0, 1.0)));
        assert!(close(vol.unbend_mid_dir(), v(1.0, 0.0, 0.0)));
        assert!(close(vol.unbend_binormal(), v(0.0, 1.0, 0.0)));
        assert!(close(vol.unbend_origin(), v(1.0, 2.0, 3.0)));
        let d = u
            .evaluate(&vol, v(0.0, 1.0, 2.0), 3, &EvalOptions::default())
            .unwrap();
        assert!(close(d[0], v(2.0, 2.0 + PI, 5.0)));
        assert_eq!(d.len(), 64);
        // the frame form agrees with the simple map through the orient map
        let s = vol
            .evaluate_simple(v(0.0, 1.0, 2.0), 0, &EvalOptions::default())
            .unwrap();
        assert!(close(s[0] + v(1.0, 2.0, 3.0), d[0]));

        // a tiny neutral distance becomes 1, a parallel mid direction is replaced
        let vol = UnbendVolume::create(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(0.0, 0.0, 5.0),
            0.0,
            0.5,
        );
        let VolumeKind::Unbend(u) = vol.kind() else {
            panic!("not an unbend")
        };
        assert_eq!(u.unbend_neutral_dist(), 1.0);
        assert_eq!(u.singularity_tol(), 0.5);
        assert!(vol.unbend_axis().dot(vol.unbend_mid_dir()).abs() < 1e-12);
    }

    #[test]
    fn boundaries_and_lines() {
        let u = unbend(1.0);
        assert!(u.is_on_boundary_simple(v(0.0, 0.0, 5.0), None).0);
        assert_eq!(
            u.is_on_boundary_simple(v(-2.0, 0.0, 0.0), None),
            (true, [false, true, false])
        );
        assert!(!u.is_on_boundary_simple(v(2.0, 0.0, 0.0), None).0);
        assert!(u.is_on_boundary_simple(v(0.05, 0.0, 0.0), Some(0.1)).0);
        // the aliased out-flags make every point "in"
        assert!(u.is_point_in_param_domain_simple());
        // crossing the discontinuity half plane
        assert!(!u.is_line_in_param_domain_simple(v(-1.0, -1.0, 0.0), v(-1.0, 1.0, 0.0)));
        // crossing y = 0 at positive x
        assert!(u.is_line_in_param_domain_simple(v(1.0, -1.0, 0.0), v(1.0, 1.0, 0.0)));
        // through the axis
        assert!(!u.is_line_in_param_domain_simple(v(0.0, -1.0, 0.0), v(0.0, 1.0, 3.0)));
        // parallel to the axis, near it
        assert!(!u.is_line_in_param_domain_simple(v(0.001, 0.001, 0.0), v(0.001, 0.001, 2.0)));
        assert!(u.is_line_in_param_domain_simple(v(1.0, 1.0, 0.0), v(1.0, 1.0, 2.0)));
        // degenerate (even on the axis: the point test is always true)
        assert!(u.is_line_in_param_domain_simple(v(1.0, 1.0, 0.0), v(1.0, 1.0, 0.0)));
        assert!(u.is_line_in_param_domain_simple(Vec3::ZERO, Vec3::ZERO));
        // the plane intersector runs (its unported callees defer)
        let r = u.is_curve_in_param_domain_simple(
            &Kernel::default(),
            &Curve::from(Line::from_points(v(1.0, 1.0, 0.0), v(2.0, 1.0, 0.0), 3)),
        );
        assert!(r.is_ok() || matches!(r, Err(SolidError::Unported { .. })));
    }

    #[test]
    fn solvers() {
        let vol = UnbendVolume::create(Vec3::ZERO, Vec3::Z, Vec3::X, 2.0, 0.01);
        let VolumeKind::Unbend(u) = vol.kind() else {
            panic!("not an unbend")
        };
        let mut sols = SolutionArray::new();
        assert!(u
            .global_point_solve_simple(&vol, v(3.0, PI, 0.5), &mut sols, None, Vol)
            .unwrap());
        let s = sols.get(0).unwrap();
        assert_eq!(s.solution_type, SolutionType::SingleValue);
        assert!((s.start.parameters[1] - 3.0).abs() < 1e-12);
        // the projection point on the discontinuity passes the (always true) check
        assert!(u
            .global_point_solve_simple(&vol, v(-1.0, 0.0, 0.0), &mut sols, None, Vol)
            .unwrap());
        assert_eq!(sols.len(), 1);
        let dom = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        assert!(u
            .global_point_solve_simple(&vol, v(3.0, 0.5, 0.5), &mut sols, Some(&dom), Vol)
            .is_err());
        let mut sol = Solution::new();
        assert!(u
            .local_point_solve_simple(&vol, v(0.5, 0.5, 0.5), &mut sol, Some(&dom), Vol)
            .unwrap());
        assert_eq!(sol.objects[0], Some(Vol));
    }

    #[test]
    fn bounding_boxes() {
        let k = &Kernel::default();
        let vol = UnbendVolume::create(Vec3::ZERO, Vec3::Z, Vec3::X, 1.0, 0.01);
        let VolumeKind::Unbend(u) = vol.kind() else {
            panic!("not an unbend")
        };
        // a box in the first quadrant maps to x in [r_min, r_max]
        let pb = Extent3d::from_bounds(1.0, 1.0, 0.0, 2.0, 2.0, 1.0);
        let mut b = Extent3d::new();
        let mut pseudo = PseudoBox::new();
        u.evaluate_bounding_box_simple(k, &vol, &pb, Some(&mut b), Some(&mut pseudo))
            .unwrap();
        assert!(b.u_min() <= 2f64.sqrt() + 1e-9 && b.u_max() >= 8f64.sqrt() - 1e-9);
        assert!(b.w_min() <= 1e-12 && b.w_max() >= 1.0 - 1e-12);
        // unbounded
        let mut un = Extent3d::new();
        un.set_unbounded();
        u.evaluate_bounding_box_simple(k, &vol, &un, Some(&mut b), Some(&mut pseudo))
            .unwrap();
        assert_eq!(b.u_max(), INFINITE_PARAMETER);
        // a flat box has zero-length edges
        let flat = Extent3d::from_bounds(1.0, 1.0, 0.0, 2.0, 2.0, 0.0);
        assert!(u
            .evaluate_bounding_box_simple(k, &vol, &flat, Some(&mut b), None)
            .is_err());
        assert!(u
            .evaluate_bounding_box_simple(k, &vol, &flat, None, None)
            .is_ok());
        assert_eq!(u.trim_param_bounding_box_simple(&pb), pb);
    }

    #[test]
    fn equality_compares_only_the_tolerance() {
        let a = UnbendVolume::from_members(1.0, 0.5);
        let b = UnbendVolume::from_members(2.0, 0.5);
        assert!(a.members_eq(&b));
        assert!(!a.members_eq(&UnbendVolume::from_members(1.0, 0.6)));
    }

    #[test]
    fn helpers() {
        assert!(is_kind_of(UNBEND_VOLUME_TYPE));
        let u = UnbendVolume::new();
        assert!(!u.is_bounded_simple());
        assert_eq!(u.natural_param_domain().u_max(), INFINITE_PARAMETER);
        assert_eq!(u.unbend_neutral_dist(), 0.0);
        assert_eq!(unbend(1.0).legal_min_u(), 0.01 - EFF_ZERO);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
