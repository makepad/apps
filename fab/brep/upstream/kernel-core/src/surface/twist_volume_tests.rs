
    use super::*;
    use crate::geom::solution_array::ObjectKind;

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

    fn twist(period: f64) -> TwistVolume {
        TwistVolume::from_members(period, ZONE_TOL_3D)
    }

    #[test]
    fn simple_map_rotates_with_w() {
        let t = twist(4.0);
        // a quarter turn at w = 1
        let d = t.evaluate_simple(v(1.0, 0.0, 1.0), 0).unwrap();
        assert!(close(d[0], v(0.0, 1.0, 1.0)));
        let inv = t.inv_evaluate_guess_point_simple(d[0]);
        assert!(close(inv[0], v(1.0, 0.0, 1.0)));
        assert!(t.evaluate_simple(v(0.0, 0.0, 0.0), 4).is_err());
    }

    #[test]
    fn simple_derivatives_match_differences() {
        let t = twist(3.0);
        let p = v(0.7, -0.4, 0.9);
        let d = t.evaluate_simple(p, 1).unwrap();
        let h = 1e-6;
        let pos = |q: Vec3| t.evaluate_simple(q, 0).unwrap()[0];
        let dw = (pos(p + v(0.0, 0.0, h)) - pos(p - v(0.0, 0.0, h))) / (2.0 * h);
        assert!((d[1] - dw).length() < 1e-6);
        let du = (pos(p + v(h, 0.0, 0.0)) - pos(p - v(h, 0.0, 0.0))) / (2.0 * h);
        assert!((d[4] - du).length() < 1e-6);
    }

    #[test]
    fn create_repairs_input_and_evaluates_in_frame() {
        let vol = TwistVolume::create(
            v(1.0, 2.0, 3.0),
            v(0.0, 0.0, 2.0),
            v(3.0, 0.0, 0.0),
            8.0,
            0.0,
        );
        let VolumeKind::Twist(t) = vol.kind() else {
            panic!("not a twist")
        };
        assert_eq!(t.period_min_dist(), ZONE_TOL_3D);
        assert_eq!(t.twist_period_dist(), 8.0);
        assert!(close(vol.twist_axis(), v(0.0, 0.0, 1.0)));
        assert!(close(vol.twist_mid_dir(), v(1.0, 0.0, 0.0)));
        assert!(close(vol.twist_binormal(), v(0.0, 1.0, 0.0)));
        assert!(close(vol.twist_origin(), v(1.0, 2.0, 3.0)));
        let d = t
            .evaluate(&vol, v(1.0, 0.0, 2.0), 3, &EvalOptions::default())
            .unwrap();
        assert!(close(d[0], v(1.0, 3.0, 5.0)));
        assert_eq!(d.len(), 64);

        // a tiny period becomes |min|, a parallel mid direction is replaced
        let vol = TwistVolume::create(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            v(0.0, 0.0, 5.0),
            0.0,
            -1.0,
        );
        let VolumeKind::Twist(t) = vol.kind() else {
            panic!("not a twist")
        };
        assert_eq!(t.twist_period_dist(), 1.0);
        assert!(vol.twist_axis().dot(vol.twist_mid_dir()).abs() < 1e-12);
    }

    #[test]
    fn bounding_boxes() {
        let t = twist(4.0);
        let mut b = Extent3d::new();
        // full turn: a circle of the largest corner radius
        let pb = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 5.0);
        t.evaluate_bounding_box_simple(&pb, Some(&mut b), None)
            .unwrap();
        let r = 2f64.sqrt();
        assert!((b.u_max() - r).abs() < 1e-15 && (b.v_min() + r).abs() < 1e-15);
        // no rotation: the parameter box
        let pb = Extent3d::from_bounds(1.0, 1.0, 0.0, 2.0, 2.0, 0.0);
        let mut pseudo = PseudoBox::new();
        t.evaluate_bounding_box_simple(&pb, Some(&mut b), Some(&mut pseudo))
            .unwrap();
        assert!((b.u_min() - 1.0).abs() < 1e-12 && (b.v_max() - 2.0).abs() < 1e-12);
        // unbounded
        let mut un = Extent3d::new();
        un.set_unbounded();
        t.evaluate_bounding_box_simple(&un, Some(&mut b), None)
            .unwrap();
        assert_eq!(b.u_max(), INFINITE_PARAMETER);
        assert!(t
            .evaluate_bounding_box_simple(&un, None, Some(&mut pseudo))
            .is_err());
        assert!(t.evaluate_bounding_box_simple(&un, None, None).is_ok());
    }

    #[test]
    fn solvers() {
        let t = twist(2.0);
        let mut sols = SolutionArray::new();
        assert!(t.global_point_solve_simple(v(1.0, 0.0, 0.5), &mut sols, None, Vol));
        let s = sols.get(0).unwrap();
        assert_eq!(s.solution_type, SolutionType::SingleValue);
        assert!((s.start.parameters[1] + 1.0).abs() < 1e-12);
        let dom = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        assert!(!t.global_point_solve_simple(v(1.0, 0.0, 0.5), &mut sols, Some(&dom), Vol));
        assert!(sols.is_empty());
        let mut sol = Solution::new();
        assert!(t.local_point_solve_simple(v(1.0, 0.0, 0.0), &mut sol, Some(&dom), Vol));
        assert_eq!(sol.objects[0], Some(Vol));
        assert!(!t.local_point_solve_simple(v(-1.0, 0.0, 0.0), &mut sol, Some(&dom), Vol));
        assert_eq!(sol.solution_type, SolutionType::Unknown);
    }

    #[test]
    fn equality_compares_only_the_minimum() {
        let a = TwistVolume::from_members(1.0, 0.5);
        let b = TwistVolume::from_members(2.0, 0.5);
        assert!(a.members_eq(&b));
        assert!(!a.members_eq(&TwistVolume::from_members(1.0, 0.6)));
    }

    #[test]
    fn helpers() {
        assert!(is_contained_to_tol(1.0, 2.0, 0.5, 0.0));
        assert!(!is_contained_to_tol(3.0, 2.0, 0.5, 0.1));
        assert_eq!(trunc_long(-2.7), -2.0);
        assert_eq!(trunc_long(f64::NAN), -9_223_372_036_854_775_808.0);
        assert!(is_kind_of(TWIST_VOLUME_TYPE));
        let t = TwistVolume::new();
        assert!(!t.is_bounded_simple());
        assert!(t.is_point_in_param_domain_simple());
        assert!(t.is_line_in_param_domain_simple());
        assert!(t.is_curve_in_param_domain_simple());
        assert_eq!(t.natural_param_domain().u_max(), INFINITE_PARAMETER);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
