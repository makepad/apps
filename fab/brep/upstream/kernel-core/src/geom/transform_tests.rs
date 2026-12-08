
    use super::*;
    use crate::geom::solution_array::ObjectKind;
    use crate::kernel::Kernel;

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

    fn map_point(t: &Transform, p: Point3) -> Point3 {
        t.evaluate_simple(p, 0).unwrap()[0]
    }

    fn assert_corner_sets_match(actual: &[Point3; 8], expected: &[Point3; 8], tol: f64) {
        let mut used = [false; 8];
        for a in actual {
            let idx = (0..8)
                .find(|&i| !used[i] && (expected[i] - *a).length() < tol)
                .expect("every pseudo-box corner should match a mapped corner");
            used[idx] = true;
        }
    }

    fn aabb_of_points(pts: &[Point3; 8]) -> Extent3d {
        let mut b = Extent3d::new();
        for p in pts {
            b.add_point(*p);
        }
        b
    }

    #[test]
    fn identity_and_canonical() {
        let t = Transform::default();
        assert_eq!(t, Transform::IDENTITY);
        let c = Transform::new(v(1.0, 2.0, 3.0), v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), None);
        assert_eq!(c.to_z_axis(), v(0.0, 0.0, 1.0));
        assert_eq!(c.to_disp(), v(1.0, 2.0, 3.0));
        assert_eq!(c.matrix()[3], [1.0, 2.0, 3.0, 1.0]);
        let mut i = c;
        i.init();
        assert_eq!(i, Transform::IDENTITY);
    }

    #[test]
    fn evaluate_and_inverse_round_trip() {
        let t = Transform::new(v(1.0, -2.0, 0.5), v(2.0, 0.0, 0.0), v(0.0, 3.0, 1.0), None);
        let d = t.evaluate_simple(v(0.25, -1.0, 4.0), 1).unwrap();
        assert_eq!(d.len(), 8);
        assert_eq!(d[4], t.to_x_axis());
        assert_eq!(d[2], t.to_y_axis());
        assert_eq!(d[1], t.to_z_axis());
        let back = t.inv_transform_point(d[0]).unwrap();
        assert!((back - v(0.25, -1.0, 4.0)).length() < 1e-12);
        assert!(t.evaluate_simple(Vec3::ZERO, MAX_DERIV + 1).is_err());
    }

    #[test]
    fn singular_and_solvers() {
        let flat = Transform::new(Vec3::ZERO, v(1.0, 0.0, 0.0), v(2.0, 0.0, 0.0), None);
        assert!(flat.inv_transform_vector(v(1.0, 1.0, 1.0)).is_err());
        let mut sols: SolutionArray<Vol> = SolutionArray::new();
        assert!(flat
            .global_point_solve_simple(Vec3::ZERO, &mut sols, Vol)
            .is_err());
        assert_eq!(sols.len(), 1);
        assert_eq!(sols.get(0).unwrap().solution_type, SolutionType::Unknown);

        let t = Transform::new(v(1.0, 1.0, 1.0), v(0.0, 1.0, 0.0), v(-1.0, 0.0, 0.0), None);
        let s = t.local_point_solve_simple(v(1.0, 2.0, 3.0), Vol).unwrap();
        assert_eq!(s.solution_type, SolutionType::SingleValue);
        assert_eq!(s.num_variables, 3);
        assert_eq!(s.objects[0], Some(Vol));
        assert_eq!(&s.start.parameters[..3], &[1.0, 0.0, 2.0]);
    }

    #[test]
    fn concat_invert_scale() {
        let mut a = Transform::new(v(1.0, 2.0, 3.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0), None);
        let b = a;
        a.invert_simple().unwrap();
        a.concat_transform(&b);
        assert!(a.approx_eq(&Transform::IDENTITY));

        let mut s = Transform::IDENTITY;
        s.scale_simple(v(2.0, 3.0, 4.0), Some(v(1.0, 1.0, 1.0)));
        assert_eq!(s.to_disp(), v(-2.0, -3.0, -4.0));
        let mut z = Transform::IDENTITY;
        z.scale_simple(Vec3::ZERO, None);
        assert!(z.invert_simple().is_err());
        z.transform_simple(&Axis2Placement::IDENTITY, Some(v(1.0, 1.0, 1.0)));
    }

    #[test]
    fn predicates_and_stubs() {
        let t = Transform::IDENTITY;
        assert!(!t.is_bounded_simple());
        assert!(t.is_curve_in_param_domain_simple());
        assert!(!t.has_discontinuities_simple(None));
        let mut d = Discontinuities3d::new();
        d.set_unaligned();
        assert!(!t.has_discontinuities_simple(Some(&mut d)));
        assert_eq!(d, Discontinuities3d::new());
        assert!(t.is_kind_of(Transform::TYPE));
        assert!(t.is_kind_of(crate::surface::volume::p1::VOLUME_TYPE));
        assert!(!t.is_kind_of(1));
        assert_eq!(t.type_code(), 22008);
        assert_eq!(t.type_string(), "SmTransform_TYPE");
        assert_eq!(t.class_string(), "SmTransform");
        let d = t.natural_param_domain();
        assert_eq!(d.u_min(), -INFINITE_PARAMETER);
        assert_eq!(
            t.evaluate_bounding_box_simple(&d, None, None, None, Ok),
            Ok(())
        );
        let mut b = Extent3d::new();
        assert!(t
            .evaluate_bounding_box_simple(&d, None, Some(&mut b), None, Ok)
            .is_err());
        let pb = PseudoBox::new();
        let mut proj_pb = PseudoBox::new();
        assert_eq!(
            t.evaluate_bounding_box_simple(&d, Some(&pb), Some(&mut b), Some(&mut proj_pb), Ok),
            Ok(())
        );
        assert_eq!(b.u_min(), -INFINITE_PARAMETER);
        assert_eq!(
            proj_pb.interval(0).map(|i| i.max()),
            Some(INFINITE_PARAMETER)
        );
    }

    #[test]
    fn wr8_non_uniform_scale_and_translation() {
        let t = Transform::new(
            v(10.0, -5.0, 3.0),
            v(2.0, 0.0, 0.0),
            v(0.0, 3.0, 0.0),
            Some(v(0.0, 0.0, 4.0)),
        );
        let param_box = Extent3d::from_bounds(1.0, -1.0, 0.0, 2.0, 1.0, 0.5);
        let param_pb = PseudoBox::new();

        // The exact affine image `[12, 14] x [-8, -2] x [3, 5]`.
        let mut opt_box = Extent3d::new();
        let mut opt_pb = PseudoBox::new();
        t.evaluate_bounding_box_simple(
            &param_box,
            Some(&param_pb),
            Some(&mut opt_box),
            Some(&mut opt_pb),
            |p| Ok(map_point(&t, p)),
        )
        .unwrap();
        assert!((opt_box.min() - v(12.0, -8.0, 3.0)).length() < 1e-12);
        assert!((opt_box.max() - v(14.0, -2.0, 5.0)).length() < 1e-12);
        assert!(opt_pb
            .interval(0)
            .unwrap()
            .are_equal_bounds(12.0, 14.0, 1e-12));
        assert!(opt_pb
            .interval(1)
            .unwrap()
            .are_equal_bounds(-8.0, -2.0, 1e-12));
        assert!(opt_pb
            .interval(2)
            .unwrap()
            .are_equal_bounds(3.0, 5.0, 1e-12));
        let expected_corners = param_box.corners().map(|c| map_point(&t, c));
        assert_corner_sets_match(&opt_pb.corners(), &expected_corners, 1e-12);
    }

    #[test]
    fn wr8_three_cycle_param_basis_and_three_cycle_transform() {
        // (a) 3-cycle and negated 3-cycle parameter PseudoBox bases under scale + translation.
        let t = Transform::new(
            v(4.0, -3.0, 2.0),
            v(2.0, 0.0, 0.0),
            v(0.0, 5.0, 0.0),
            Some(v(0.0, 0.0, 3.0)),
        );
        let param_box = Extent3d::from_bounds(1.0, 2.0, -1.0, 3.0, 4.0, 2.0);
        let expected_corners = param_box.corners().map(|c| map_point(&t, c));
        let expected_aabb = aabb_of_points(&expected_corners);
        assert_eq!(expected_aabb.min(), v(6.0, 7.0, -1.0));
        assert_eq!(expected_aabb.max(), v(10.0, 17.0, 8.0));

        for basis in [[Vec3::Y, Vec3::Z, Vec3::X], [-Vec3::Y, Vec3::Z, -Vec3::X]] {
            let mut param_pb = PseudoBox::new();
            param_pb.set_basis(basis[0], basis[1], basis[2]).unwrap();

            let mut opt_box = Extent3d::new();
            let mut opt_pb = PseudoBox::new();
            t.evaluate_bounding_box_simple(
                &param_box,
                Some(&param_pb),
                Some(&mut opt_box),
                Some(&mut opt_pb),
                |p| Ok(map_point(&t, p)),
            )
            .unwrap();
            assert_corner_sets_match(&opt_pb.corners(), &expected_corners, 1e-12);
            assert!((opt_box.min() - expected_aabb.min()).length() < 1e-12);
            assert!((opt_box.max() - expected_aabb.max()).length() < 1e-12);
        }

        // (b) Canonical `param_pb` under a 3-cycle rotation + translation transform:
        // `opt_box` circumscribes `this_proj_pb` (`basis = [Y, Z, X]`) by basis.
        let t_rot = Transform::new(
            v(10.0, -5.0, 7.0),
            Vec3::Y * 2.0,
            Vec3::Z * 3.0,
            Some(Vec3::X * 4.0),
        );
        let rot_corners = param_box.corners().map(|c| map_point(&t_rot, c));
        let rot_aabb = aabb_of_points(&rot_corners);
        let mut rot_box = Extent3d::new();
        let mut rot_pb = PseudoBox::new();
        t_rot
            .evaluate_bounding_box_simple(
                &param_box,
                Some(&PseudoBox::new()),
                Some(&mut rot_box),
                Some(&mut rot_pb),
                |p| Ok(map_point(&t_rot, p)),
            )
            .unwrap();
        assert_corner_sets_match(&rot_pb.corners(), &rot_corners, 1e-12);
        assert!((rot_box.min() - rot_aabb.min()).length() < 1e-12);
        assert!((rot_box.max() - rot_aabb.max()).length() < 1e-12);
    }

    #[test]
    fn wr8_shear_with_translation() {
        // Non-orthogonal linear map: columns have non-zero pairwise dot products, so
        // `o · axis != o_param * |axis|^2`.
        let t = Transform::new(
            v(3.0, -2.0, 5.0),
            v(2.0, 1.0, 0.0),
            v(0.0, 3.0, 1.0),
            Some(v(1.0, 0.0, 4.0)),
        );
        let param_box = Extent3d::from_bounds(-1.0, 0.5, -2.0, 2.0, 2.5, 1.0);
        let expected_corners = param_box.corners().map(|c| map_point(&t, c));
        let expected_aabb = aabb_of_points(&expected_corners);

        for basis in [[Vec3::X, Vec3::Y, Vec3::Z], [-Vec3::Z, Vec3::X, -Vec3::Y]] {
            let mut param_pb = PseudoBox::new();
            param_pb.set_basis(basis[0], basis[1], basis[2]).unwrap();

            let mut opt_box = Extent3d::new();
            let mut opt_pb = PseudoBox::new();
            t.evaluate_bounding_box_simple(
                &param_box,
                Some(&param_pb),
                Some(&mut opt_box),
                Some(&mut opt_pb),
                |p| Ok(map_point(&t, p)),
            )
            .unwrap();
            assert!(!opt_pb.is_orthogonal_basis());
            assert_corner_sets_match(&opt_pb.corners(), &expected_corners, 1e-12);
            assert!((opt_box.min() - expected_aabb.min()).length() < 1e-12);
            assert!((opt_box.max() - expected_aabb.max()).length() < 1e-12);
        }
    }

    #[test]
    fn wr8_partially_unbounded_and_singular_and_volume_dispatch() {
        let k_on = Kernel::default();

        // 1. Partially unbounded `param_box`.
        let t_scale = Transform::new(
            v(5.0, -1.0, 2.0),
            v(2.0, 0.0, 0.0),
            v(0.0, 3.0, 0.0),
            Some(v(0.0, 0.0, 4.0)),
        );
        let partial_box =
            Extent3d::from_bounds(-INFINITE_PARAMETER, 1.0, -1.0, 2.0, 3.0, INFINITE_PARAMETER);
        let mut p_box = Extent3d::new();
        let mut p_pb = PseudoBox::new();
        t_scale
            .evaluate_bounding_box_simple(
                &partial_box,
                Some(&PseudoBox::new()),
                Some(&mut p_box),
                Some(&mut p_pb),
                |p| Ok(map_point(&t_scale, p)),
            )
            .unwrap();
        assert_eq!(p_box.u_min(), -INFINITE_PARAMETER);
        assert!((p_box.u_max() - 9.0).abs() < 1e-12);
        assert!((p_box.v_min() - 2.0).abs() < 1e-12);
        assert!((p_box.v_max() - 8.0).abs() < 1e-12);
        assert!((p_box.w_min() + 2.0).abs() < 1e-12);
        assert_eq!(p_box.w_max(), INFINITE_PARAMETER);
        assert_eq!(p_pb.interval(0).unwrap().min(), -INFINITE_PARAMETER);
        assert!((p_pb.interval(0).unwrap().max() - 9.0).abs() < 1e-12);
        assert!(p_pb.interval(1).unwrap().are_equal_bounds(2.0, 8.0, 1e-12));
        assert!((p_pb.interval(2).unwrap().min() + 2.0).abs() < 1e-12);
        assert_eq!(p_pb.interval(2).unwrap().max(), INFINITE_PARAMETER);

        // 2. Singular transform (`rank < 3`): falls back to corner sampling on bounded boxes
        // and to unbounded on unbounded boxes without `NaN` or division by zero.
        let t_sing = Transform::new(v(1.0, 2.0, 3.0), v(2.0, 0.0, 0.0), v(4.0, 0.0, 0.0), None);
        let bounded_box = Extent3d::from_bounds(-1.0, 0.5, -2.0, 3.0, 1.5, 4.0);
        let sing_vol = Volume::new(VolumeKind::Transform(t_sing));
        let mut sing_box = Extent3d::new();
        let mut sing_pb = PseudoBox::new();
        sing_vol
            .evaluate_bounding_box_simple(
                &k_on,
                &bounded_box,
                Some(&PseudoBox::new()),
                Some(&mut sing_box),
                Some(&mut sing_pb),
            )
            .unwrap();
        assert!((sing_box.min() - v(1.0, 2.0, 3.0)).length() < 1e-12);
        assert!((sing_box.max() - v(13.0, 2.0, 3.0)).length() < 1e-12);
        assert!(sing_pb
            .interval(0)
            .unwrap()
            .are_equal_bounds(1.0, 13.0, 1e-12));
        assert!(sing_pb
            .interval(1)
            .unwrap()
            .are_equal_bounds(2.0, 2.0, 1e-12));
        assert!(sing_pb
            .interval(2)
            .unwrap()
            .are_equal_bounds(3.0, 3.0, 1e-12));

        let mut sing_unb_box = Extent3d::new();
        let mut sing_unb_pb = PseudoBox::new();
        sing_vol
            .evaluate_bounding_box_simple(
                &k_on,
                &partial_box,
                Some(&PseudoBox::new()),
                Some(&mut sing_unb_box),
                Some(&mut sing_unb_pb),
            )
            .unwrap();
        assert_eq!(sing_unb_box.u_min(), -INFINITE_PARAMETER);
        assert_eq!(sing_unb_box.w_max(), INFINITE_PARAMETER);
        assert_eq!(sing_unb_pb.interval(1).unwrap().max(), INFINITE_PARAMETER);

        // 3. `Volume` dispatch.
        let vol = Volume::new(VolumeKind::Transform(t_scale));
        let mut vol_opt_box = Extent3d::new();
        let mut vol_opt_pb = PseudoBox::new();
        vol.evaluate_bounding_box_simple(
            &k_on,
            &bounded_box,
            Some(&PseudoBox::new()),
            Some(&mut vol_opt_box),
            Some(&mut vol_opt_pb),
        )
        .unwrap();
        assert!((vol_opt_box.min() - v(3.0, 0.5, -6.0)).length() < 1e-12);
        assert!((vol_opt_box.max() - v(11.0, 3.5, 18.0)).length() < 1e-12);
        let expected_vol_corners = bounded_box.corners().map(|c| map_point(&t_scale, c));
        assert_corner_sets_match(&vol_opt_pb.corners(), &expected_vol_corners, 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
