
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

    fn bend(d: f64) -> BendVolume {
        BendVolume::from_members(d, 0.01)
    }

    #[test]
    fn simple_map_rolls_planes() {
        let b = bend(2.0);
        // a quarter of the neutral circle at radius 3
        let d = b.evaluate_simple(v(3.0, PI, 1.0), 0).unwrap();
        assert!(close(d[0], v(0.0, 3.0, 1.0)));
        let (g, ok) = b.inv_evaluate_guess_point_simple(d[0]);
        assert!(ok);
        assert!(close(g[0], v(3.0, PI, 1.0)));
        assert_eq!(b.evaluate_simple(v(1.0, 0.0, 0.0), 3).unwrap().len(), 64);
        assert!(b.evaluate_simple(v(1.0, 0.0, 0.0), 4).is_err());
    }

    #[test]
    fn simple_derivatives_match_differences() {
        let b = bend(1.5);
        let p = v(0.7, -0.4, 0.9);
        let d = b.evaluate_simple(p, 3).unwrap();
        let h = 1e-6;
        let pos = |q: Vec3| b.evaluate_simple(q, 0).unwrap()[0];
        let du = (pos(p + v(h, 0.0, 0.0)) - pos(p - v(h, 0.0, 0.0))) / (2.0 * h);
        assert!((d[16] - du).length() < 1e-6);
        let dv = (pos(p + v(0.0, h, 0.0)) - pos(p - v(0.0, h, 0.0))) / (2.0 * h);
        assert!((d[4] - dv).length() < 1e-6);
        // Dv at n = 1 is index 2; its v derivative is Dvv, its u derivative Duv
        let first = |q: Vec3| b.evaluate_simple(q, 1).unwrap()[2];
        let dvv = (first(p + v(0.0, h, 0.0)) - first(p - v(0.0, h, 0.0))) / (2.0 * h);
        assert!((d[8] - dvv).length() < 1e-5);
        let duv = (first(p + v(h, 0.0, 0.0)) - first(p - v(h, 0.0, 0.0))) / (2.0 * h);
        assert!((d[20] - duv).length() < 1e-5);
    }

    #[test]
    fn create_repairs_input_and_evaluates_in_frame() {
        let vol = BendVolume::create(
            v(1.0, 2.0, 3.0),
            v(0.0, 0.0, 2.0),
            v(3.0, 0.0, 0.0),
            2.0,
            0.0,
        );
        let VolumeKind::Bend(b) = vol.kind() else {
            panic!("not a bend")
        };
        assert_eq!(b.singularity_tol(), ZONE_TOL_3D);
        assert_eq!(b.bend_neutral_dist(), 2.0);
        assert!(close(vol.bend_axis(), v(0.0, 0.0, 1.0)));
        assert!(close(vol.bend_mid_dir(), v(1.0, 0.0, 0.0)));
        assert!(close(vol.bend_binormal(), v(0.0, 1.0, 0.0)));
        assert!(close(vol.bend_origin(), v(1.0, 2.0, 3.0)));
        let d = b
            .evaluate(&vol, v(2.0, PI, 2.0), 3, &EvalOptions::default())
            .unwrap();
        assert!(close(d[0], v(1.0, 4.0, 5.0)));
        assert_eq!(d.len(), 64);
        assert!(b
            .evaluate(&vol, v(2.0, PI, 2.0), 4, &EvalOptions::default())
            .is_err());
        // the frame form agrees with the simple map through the orient map
        let s = vol
            .evaluate_simple(v(2.0, PI, 2.0), 0, &EvalOptions::default())
            .unwrap();
        assert!(close(s[0] + v(1.0, 2.0, 3.0), d[0]));

        // a tiny neutral distance becomes 1, a parallel mid direction is replaced
        let vol = BendVolume::create(Vec3::ZERO, Vec3::Z, v(0.0, 0.0, 5.0), 0.0, 0.5);
        let VolumeKind::Bend(b) = vol.kind() else {
            panic!("not a bend")
        };
        assert_eq!(b.bend_neutral_dist(), 1.0);
        assert_eq!(b.singularity_tol(), 0.5);
        assert!(vol.bend_axis().dot(vol.bend_mid_dir()).abs() < 1e-12);
    }

    #[test]
    fn domain_predicates() {
        let b = bend(1.0);
        assert!(b.is_bounded_simple());
        let dom = b.natural_param_domain();
        assert_eq!(dom.u_min(), 0.01);
        assert_eq!(dom.v_max(), PI);
        assert!(b.is_point_in_param_domain_simple(v(1.0, 3.0, -7.0)));
        assert!(b.is_point_in_param_domain_simple(v(1.0, PI, 0.0)));
        assert!(!b.is_point_in_param_domain_simple(v(1.0, 3.2, 0.0)));
        assert!(!b.is_point_in_param_domain_simple(v(0.005, 0.0, 0.0)));
        assert!(b.is_line_in_param_domain_simple(v(1.0, -3.0, 0.0), v(2.0, 3.0, 1.0)));
        assert!(!b.is_line_in_param_domain_simple(v(1.0, -3.0, 0.0), v(-2.0, 3.0, 1.0)));
        let k = Kernel::default();
        let seg = |a, c| Curve::from(Line::from_points(a, c, 3));
        assert!(b
            .is_curve_in_param_domain_simple(&k, &seg(v(1.0, 1.0, 0.0), v(2.0, 1.0, 0.0)))
            .unwrap());
        assert!(!b
            .is_curve_in_param_domain_simple(&k, &seg(v(1.0, 1.0, 0.0), v(-2.0, 1.0, 0.0)))
            .unwrap());
    }

    #[test]
    fn trim() {
        let b = bend(1.0);
        let mut t = Extent3d::new();
        let pb = Extent3d::from_bounds(-1.0, -1.0, 0.0, 2.0, 1.0, 1.0);
        b.trim_param_bounding_box_simple(&pb, &mut t).unwrap();
        assert_eq!(t, Extent3d::from_bounds(0.01, -1.0, 0.0, 2.0, 1.0, 1.0));
        // entirely below the tolerance
        let below = Extent3d::from_bounds(-1.0, -1.0, 0.0, 0.0, 1.0, 1.0);
        assert!(b.trim_param_bounding_box_simple(&below, &mut t).is_err());
        assert_eq!(t, Extent3d::new());
        // a box crossing the period's seam takes the whole period (WR-60)
        let across = Extent3d::from_bounds(1.0, 0.0, 0.0, 2.0, 4.0, 1.0);
        let mut t = pb;
        b.trim_param_bounding_box_simple(&across, &mut t).unwrap();
        assert_eq!(t, Extent3d::from_bounds(1.0, -PI, 0.0, 2.0, PI, 1.0));
        // a box beyond the period shifts into it by one period
        let beyond = Extent3d::from_bounds(1.0, 4.0, 0.0, 2.0, 5.0, 1.0);
        b.trim_param_bounding_box_simple(&beyond, &mut t).unwrap();
        assert!((t.v_min() - (4.0 - 2.0 * PI)).abs() < 1e-12);
        assert!((t.v_max() - (5.0 - 2.0 * PI)).abs() < 1e-12);
        // a NaN is refused with the empty box
        let nan = Extent3d::from_bounds(1.0, f64::NAN, 0.0, 2.0, 1.0, 1.0);
        let mut t = pb;
        assert!(b.trim_param_bounding_box_simple(&nan, &mut t).is_err());
        assert_eq!(t, Extent3d::new());
        // a bend of neutral distance 0 trims v to 0, and refuses a box off v = 0
        let flat = bend(0.0);
        let mut t = pb;
        flat.trim_param_bounding_box_simple(&pb, &mut t).unwrap();
        assert_eq!(t, Extent3d::from_bounds(0.01, 0.0, 0.0, 2.0, 0.0, 1.0));
        let off = Extent3d::from_bounds(1.0, 0.5, 0.0, 2.0, 1.0, 1.0);
        assert!(flat.trim_param_bounding_box_simple(&off, &mut t).is_err());
        assert_eq!(t, Extent3d::new());
    }

    #[test]
    fn bounding_boxes() {
        let b = bend(1.0);
        // a quarter shell in the first quadrant
        let pb = Extent3d::from_bounds(1.0, 0.0, 0.0, 2.0, PI / 2.0, 1.0);
        let mut bx = Extent3d::new();
        let mut pseudo = PseudoBox::new();
        b.evaluate_bounding_box_simple(&pb, Some(&mut bx), Some(&mut pseudo));
        assert!((bx.u_max() - 2.0).abs() < 1e-12 && bx.u_min().abs() < 1e-12);
        assert!((bx.v_max() - 2.0).abs() < 1e-12 && bx.v_min().abs() < 1e-12);
        assert_eq!((bx.w_min(), bx.w_max()), (0.0, 1.0));
        assert!(close(
            pseudo.basis()[0],
            v(0.5f64.sqrt(), 0.5f64.sqrt(), 0.0)
        ));
        // u reaching SM_INFINITE_PARAMETER
        let inf = Extent3d::from_bounds(1.0, 0.1, 0.0, INFINITE_PARAMETER, 0.2, 1.0);
        b.evaluate_bounding_box_simple(&inf, Some(&mut bx), None);
        assert_eq!(bx.u_max(), INFINITE_PARAMETER);
        assert_eq!(bx.v_max(), INFINITE_PARAMETER);
        // no output requested
        b.evaluate_bounding_box_simple(&pb, None, None);
    }

    #[test]
    fn solvers() {
        let b = bend(2.0);
        let mut sols = SolutionArray::new();
        assert!(b.global_point_solve_simple(v(0.0, 3.0, 0.5), &mut sols, Vol));
        assert_eq!(sols.len(), 1);
        let s = sols.get(0).unwrap();
        assert_eq!(s.solution_type, SolutionType::SingleValue);
        assert!((s.start.parameters[1] - PI).abs() < 1e-12);
        // on the seam: two solutions, the local solve picks the closer one
        assert!(b.global_point_solve_simple(v(-3.0, 0.0, 0.5), &mut sols, Vol));
        assert_eq!(sols.len(), 2);
        let mut sol = Solution::new();
        assert!(b.local_point_solve_simple(v(-3.0, 0.0, 0.5), v(3.0, -6.0, 0.5), &mut sol, Vol));
        assert!((sol.start.parameters[1] + 2.0 * PI).abs() < 1e-12);
        assert_eq!(sol.objects[0], Some(Vol));
        // near the axis the guess fails but is still written
        let (g, ok) = b.inv_evaluate_guess_point_simple(v(0.001, 0.0, 1.0));
        assert!(!ok);
        assert_eq!(g, vec![v(0.001, 0.0, 1.0)]);
    }

    #[test]
    fn equality_and_helpers() {
        let a = BendVolume::from_members(1.0, 0.5);
        assert!(a.members_eq(&BendVolume::from_members(1.0, 0.5)));
        assert!(!a.members_eq(&BendVolume::from_members(2.0, 0.5)));
        assert!(!a.members_eq(&BendVolume::from_members(1.0, 0.6)));
        assert!(is_kind_of(BEND_VOLUME_TYPE));
        assert_eq!(BendVolume::new().bend_neutral_dist(), 0.0);
        assert_eq!(bend(1.0).legal_min_u(), 0.01 - EFF_ZERO);
        assert_eq!(clamp_to_period(4.0, -PI, PI), 4.0 - 2.0 * PI);
    }

    #[test]
    fn read_from_db_reads_the_base_data() {
        let text = "2.5\n0.01\n1\nObject Type 22008\n1 0 0 0\n0 1 0 0\n0 0 1 0\n1 2 3 1\n0\n0\n0\n";
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let vol = BendVolume::read_from_db(&mut db, 30).unwrap();
        let VolumeKind::Bend(b) = vol.kind() else {
            panic!("not a bend")
        };
        assert_eq!(b.bend_neutral_dist(), 2.5);
        assert_eq!(b.singularity_tol(), 0.01);
        assert!(vol.orient_map().is_none());
        let next = vol.next_map().unwrap();
        assert!(matches!(next.kind(), VolumeKind::Transform(_)));
        assert!(next.next_map().is_none());
    }

    #[test]
    fn wr59_wide_angle_pseudo_box_contains_image() {
        fn assert_grid_contained(b: &BendVolume, pb: &Extent3d, pseudo: &PseudoBox) {
            for iu in 0..=8 {
                let tu = f64::from(iu) / 8.0;
                let u = pb.u_min() + (pb.u_max() - pb.u_min()) * tu;
                for iv in 0..=24 {
                    let tv = f64::from(iv) / 24.0;
                    let vv = pb.v_min() + (pb.v_max() - pb.v_min()) * tv;
                    for iw in 0..=2 {
                        let tw = f64::from(iw) / 2.0;
                        let w = pb.w_min() + (pb.w_max() - pb.w_min()) * tw;
                        let p = b.evaluate_simple(v(u, vv, w), 0).unwrap()[0];
                        assert!(pseudo.contains_point(p, EFF_ZERO));
                    }
                }
            }
        }

        let b = bend(1.0);
        // WR-59 trigger (`b_box_unit_both_poles`): d = 1, u in [0.5, 1.5], v in [-2, 2].
        // Upstream's pseudo box takes `sin(theta_end)` and misses the corner and the pole.
        let pb = Extent3d::from_bounds(0.5, -2.0, -1.0, 1.5, 2.0, 1.0);
        let corner = b.evaluate_simple(v(1.5, 2.0, 0.0), 0).unwrap()[0];
        let pole = b.evaluate_simple(v(1.5, PI / 2.0, 0.0), 0).unwrap()[0];
        let mut bx_fix = Extent3d::new();
        let mut pseudo_fix = PseudoBox::new();
        b.evaluate_bounding_box_simple(&pb, Some(&mut bx_fix), Some(&mut pseudo_fix));
        assert!(bx_fix.contains_point(corner, EFF_ZERO));
        assert!(bx_fix.contains_point(pole, EFF_ZERO));
        assert!((pseudo_fix.intervals()[0].min() - 1.5 * det::cos(2.0_f64)).abs() < 1e-12);
        assert_eq!(pseudo_fix.intervals()[0].max(), 1.5);
        assert_eq!(pseudo_fix.intervals()[1].min(), -1.5);
        assert_eq!(pseudo_fix.intervals()[1].max(), 1.5);
        assert_eq!(pseudo_fix.intervals()[2].min(), -1.0);
        assert_eq!(pseudo_fix.intervals()[2].max(), 1.0);
        assert!(pseudo_fix.contains_point(corner, EFF_ZERO));
        assert!(pseudo_fix.contains_point(pole, EFF_ZERO));
        assert_grid_contained(&b, &pb, &pseudo_fix);

        // Narrow angle (half_angle = 0.4 <= pi / 2) with off-center theta_mid = 0.6.
        let b_narrow = bend(2.5);
        let pb_narrow = Extent3d::from_bounds(0.8, 0.5, -0.5, 2.2, 2.5, 0.5);
        let mut pseudo_narrow = PseudoBox::new();
        b_narrow.evaluate_bounding_box_simple(&pb_narrow, None, Some(&mut pseudo_narrow));
        assert!((pseudo_narrow.intervals()[0].min() - 0.8 * det::cos(0.4_f64)).abs() < 1e-12);
        assert!((pseudo_narrow.intervals()[0].max() - 2.2).abs() < 1e-12);
        assert!((pseudo_narrow.intervals()[1].max() - 2.2 * det::sin(0.4_f64)).abs() < 1e-12);
        assert_grid_contained(&b_narrow, &pb_narrow, &pseudo_narrow);

        // Off-center wide angle (half_angle = 1.8 in (pi / 2, pi)).
        let b_wide = bend(1.5);
        let pb_wide = Extent3d::from_bounds(0.6, -0.9, 0.0, 1.8, 4.5, 2.0);
        let mut pseudo_wide_fix = PseudoBox::new();
        b_wide.evaluate_bounding_box_simple(&pb_wide, None, Some(&mut pseudo_wide_fix));
        let wide_corner = b_wide.evaluate_simple(v(1.8, 4.5, 1.0), 0).unwrap()[0];
        assert!(pseudo_wide_fix.contains_point(wide_corner, EFF_ZERO));
        assert_grid_contained(&b_wide, &pb_wide, &pseudo_wide_fix);

        // Full primary period (half_angle == pi) and super-period (half_angle > pi).
        for half_span in [PI, 4.0] {
            let pb_full = Extent3d::from_bounds(0.5, -half_span, 0.0, 1.5, half_span, 1.0);
            let mut pseudo_full_fix = PseudoBox::new();
            b.evaluate_bounding_box_simple(&pb_full, None, Some(&mut pseudo_full_fix));
            let seam_pt = b.evaluate_simple(v(1.5, PI, 0.5), 0).unwrap()[0];
            assert!(pseudo_full_fix.contains_point(seam_pt, EFF_ZERO));
            assert_eq!(pseudo_full_fix.intervals()[0].min(), -1.5);
            assert_eq!(pseudo_full_fix.intervals()[0].max(), 1.5);
            assert_eq!(pseudo_full_fix.intervals()[1].min(), -1.5);
            assert_eq!(pseudo_full_fix.intervals()[1].max(), 1.5);
            assert_grid_contained(&b, &pb_full, &pseudo_full_fix);
        }

        // Inside-out parameter box leaves pseudo box untouched.
        let empty = Extent3d::new();
        let mut untouched = PseudoBox::new();
        b.evaluate_bounding_box_simple(&empty, None, Some(&mut untouched));
        assert!(untouched.has_negative_volume());

        // So does a bend of neutral distance 0, whose angles are not defined.
        let mut untouched_flat = PseudoBox::new();
        bend(0.0).evaluate_bounding_box_simple(&pb, None, Some(&mut untouched_flat));
        assert!(untouched_flat.has_negative_volume());
    }

    #[test]
    fn wr59_unbounded_u_downward_angles() {
        let b = bend(1.0);
        // WR-59 unbounded-u trigger (`b_box_unit_inf_u_down`): u in [1, inf), v in [-1, -0.2].
        // Upstream takes the y maximum from cosines (0.98, above the image).
        let inf_down = Extent3d::from_bounds(1.0, -1.0, 0.0, INFINITE_PARAMETER, -0.2, 1.0);
        let mut bx_fix = Extent3d::new();
        let mut pseudo_fix = PseudoBox::new();
        b.evaluate_bounding_box_simple(&inf_down, Some(&mut bx_fix), Some(&mut pseudo_fix));
        assert!((bx_fix.v_max() - det::sin(-0.2_f64)).abs() < 1e-12);
        assert!(bx_fix.v_max() < 0.0);
        assert_eq!(bx_fix.v_min(), -INFINITE_PARAMETER);
        assert!((pseudo_fix.intervals()[0].min() - det::cos(0.4_f64)).abs() < 1e-12);
        assert_eq!(pseudo_fix.intervals()[0].max(), INFINITE_PARAMETER);
        assert_eq!(pseudo_fix.intervals()[1].min(), -INFINITE_PARAMETER);
        assert_eq!(pseudo_fix.intervals()[1].max(), INFINITE_PARAMETER);

        for u in [1.0, 2.5, 100.0, 1.0e5] {
            for iv in 0..=16 {
                let vv = -1.0 + 0.8 * (f64::from(iv) / 16.0);
                let p = b.evaluate_simple(v(u, vv, 0.5), 0).unwrap()[0];
                assert!(bx_fix.contains_point(p, EFF_ZERO));
                assert!(pseudo_fix.contains_point(p, EFF_ZERO));
            }
        }

        // Third-quadrant downward angles: sin(-3) > sin(-2), while cos(-2) > cos(-3).
        let inf_q3 = Extent3d::from_bounds(2.0, -3.0, 0.0, INFINITE_PARAMETER, -2.0, 1.0);
        let mut bx_q3_fix = Extent3d::new();
        b.evaluate_bounding_box_simple(&inf_q3, Some(&mut bx_q3_fix), None);
        assert!((bx_q3_fix.v_max() - 2.0 * det::sin(-3.0_f64)).abs() < 1e-12);

        // Wide-angle unbounded u propagates +-INFINITE_PARAMETER on both pseudo-box axes.
        let inf_wide = Extent3d::from_bounds(0.5, -2.0, 0.0, INFINITE_PARAMETER, 2.0, 1.0);
        let mut pseudo_inf_wide = PseudoBox::new();
        b.evaluate_bounding_box_simple(&inf_wide, None, Some(&mut pseudo_inf_wide));
        assert_eq!(pseudo_inf_wide.intervals()[0].min(), -INFINITE_PARAMETER);
        assert_eq!(pseudo_inf_wide.intervals()[0].max(), INFINITE_PARAMETER);
        assert_eq!(pseudo_inf_wide.intervals()[1].min(), -INFINITE_PARAMETER);
        assert_eq!(pseudo_inf_wide.intervals()[1].max(), INFINITE_PARAMETER);
    }

    #[test]
    fn wr60_across_period_and_shifted_period_trim() {
        let b = bend(1.0);
        let stale = Extent3d::from_bounds(9.0, 8.0, 7.0, 19.0, 18.0, 17.0);

        // WR-60 trigger (`trim_unit_across_period`): d = 1, v in [2.0, 4.5] crosses pi.
        // Upstream clamps the two ends apart, gets an inverted box and leaves `stale`.
        let across = Extent3d::from_bounds(1.0, 2.0, 0.0, 2.0, 4.5, 1.0);
        let mut t_fix = stale;
        b.trim_param_bounding_box_simple(&across, &mut t_fix)
            .unwrap();
        assert!(!t_fix.has_negative_volume());
        assert_eq!(t_fix, Extent3d::from_bounds(1.0, -PI, 0.0, 2.0, PI, 1.0));
        for iv in 0..=20 {
            let vv = 2.0 + 2.5 * (f64::from(iv) / 20.0);
            let wrapped = clamp_to_period(vv, -PI, PI);
            assert!(t_fix.contains_point(v(1.5, wrapped, 0.5), EFF_ZERO));
        }

        // Shifted periodic intervals that do not cross +-pi shift cleanly into [-pi, pi].
        let shifted_pos =
            Extent3d::from_bounds(-0.5, 2.0 * PI - 0.5, -1.0, 2.0, 2.0 * PI + 0.5, 3.0);
        let mut t_shift_fix = stale;
        b.trim_param_bounding_box_simple(&shifted_pos, &mut t_shift_fix)
            .unwrap();
        assert!((t_shift_fix.u_min() - 0.01).abs() < 1e-12);
        assert!((t_shift_fix.u_max() - 2.0).abs() < 1e-12);
        assert!((t_shift_fix.v_min() - (-0.5)).abs() < 1e-12);
        assert!((t_shift_fix.v_max() - 0.5).abs() < 1e-12);
        assert_eq!((t_shift_fix.w_min(), t_shift_fix.w_max()), (-1.0, 3.0));

        let shifted_neg =
            Extent3d::from_bounds(0.5, -2.0 * PI - 0.4, 0.0, 1.5, -2.0 * PI + 0.6, 1.0);
        let mut t_neg_fix = stale;
        b.trim_param_bounding_box_simple(&shifted_neg, &mut t_neg_fix)
            .unwrap();
        assert!((t_neg_fix.v_min() - (-0.4)).abs() < 1e-12);
        assert!((t_neg_fix.v_max() - 0.6).abs() < 1e-12);

        // Boundary graze within EFF_ZERO snaps to pi instead of expanding to [-pi, pi].
        let graze = Extent3d::from_bounds(0.5, PI - 0.2, 0.0, 1.5, PI + 0.5 * EFF_ZERO, 1.0);
        let mut t_graze = stale;
        b.trim_param_bounding_box_simple(&graze, &mut t_graze)
            .unwrap();
        assert!((t_graze.v_min() - (PI - 0.2)).abs() < 1e-12);
        assert!((t_graze.v_max() - PI).abs() <= EFF_ZERO);

        // Full-period / wide (`trim_unit_wide_period`) and unbounded v expand to [-pi, pi].
        for wide in [
            Extent3d::from_bounds(1.0, -8.0, 0.0, 2.0, 8.0, 1.0),
            Extent3d::from_bounds(1.0, -INFINITE_PARAMETER, 0.0, 2.0, INFINITE_PARAMETER, 1.0),
        ] {
            let mut t_wide = stale;
            b.trim_param_bounding_box_simple(&wide, &mut t_wide)
                .unwrap();
            assert_eq!(t_wide, Extent3d::from_bounds(1.0, -PI, 0.0, 2.0, PI, 1.0));
        }

        // Boxes wholly below singularity_tol or inside-out fail and reset trim_box.
        let below = Extent3d::from_bounds(-2.0, -1.0, 0.0, 0.005, 1.0, 1.0);
        let mut t_err = stale;
        assert!(b
            .trim_param_bounding_box_simple(&below, &mut t_err)
            .is_err());
        assert!(t_err.has_negative_volume());

        let mut t_empty = stale;
        assert!(b
            .trim_param_bounding_box_simple(&Extent3d::new(), &mut t_empty)
            .is_err());
        assert!(t_empty.has_negative_volume());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
