
    use super::*;
    use crate::curve::line::Line;
    use crate::error::SM_ERR;
    use crate::geom::vector3d::Vec3;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::spiral::allocate_nurb_volume;
    use crate::surface::volume::{Volume, VolumeKind};

    /// A volume with the given degrees and knot vectors (control points on a grid).
    fn volume(deg: [usize; 3], knots: [&[f64]; 3]) -> BSplineVolume {
        let hi = [0, 1, 2].map(|d| knots[d].len() - deg[d] - 2);
        let kn = [0, 1, 2].map(|d| knots[d].len() - 1);
        let mut n = allocate_nurb_volume(hi, deg, kn).unwrap();
        for (d, k) in knots.iter().enumerate() {
            n.knots_mut(d).copy_from_slice(k);
        }
        for (i, c) in n.cpts_mut().iter_mut().enumerate() {
            let f = i as f64;
            *c = CPoint::new(f, 2.0 * f, -f, 1.0);
        }
        BSplineVolume::new(n)
    }

    fn unit_cube() -> BSplineVolume {
        let k: &[f64] = &[0.0, 0.0, 1.0, 1.0];
        volume([1, 1, 1], [k, k, k])
    }

    #[test]
    fn representational_continuities() {
        // cubic in u with a double interior knot at 0.5 and a single one at 0.25
        let ku: &[f64] = &[0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0];
        let k: &[f64] = &[0.0, 0.0, 1.0, 1.0];
        let v = volume([3, 1, 1], [ku, k, k]);
        let mut d = DirectionDiscontinuities {
            unaligned: true,
            min_cont: ContinuityType::G1,
            params: vec![9.0],
            conts: vec![],
        };
        v.calculate_continuities_simple(&Kernel::default(), VolumeParam::U, &mut d, false)
            .unwrap();
        assert!(d.unaligned);
        assert_eq!(d.params, vec![0.0, 0.25, 0.5, 1.0]);
        // the ends are discontinuous; degree 3 less multiplicity 1 and 2 inside (WR-49)
        assert_eq!(
            d.conts,
            vec![
                ContinuityType::Discontinuous,
                ContinuityType::C1C2,
                ContinuityType::C1,
                ContinuityType::Discontinuous,
            ]
        );
        assert_eq!(d.min_cont, ContinuityType::C1);
    }

    #[test]
    fn interior_knot_multiplicity_above_degree_is_discontinuous() {
        for degree in 0..=3 {
            // Two independent Bezier pieces: the join has multiplicity p + 1,
            // so the representation permits a jump, including when p is zero.
            let knots: Vec<_> = [0.0, 0.5, 1.0]
                .into_iter()
                .flat_map(|knot| std::iter::repeat_n(knot, degree + 1))
                .collect();
            let v = volume([degree; 3], [&knots; 3]);
            let k = Kernel::default();
            for param in [VolumeParam::U, VolumeParam::V, VolumeParam::W] {
                let mut out = DirectionDiscontinuities {
                    unaligned: false,
                    min_cont: ContinuityType::Undefined,
                    params: vec![],
                    conts: vec![],
                };
                v.calculate_continuities_simple(&k, param, &mut out, false)
                    .unwrap();
                assert_eq!(out.params, vec![0.0, 0.5, 1.0]);
                assert_eq!(out.conts[1], ContinuityType::Discontinuous);
                assert_eq!(out.min_cont, ContinuityType::Discontinuous);
            }
            let vol = Volume::new(VolumeKind::BSpline(v.clone()));
            let mut disc = Discontinuities3d::new();
            assert!(vol.has_discontinuities(&k, Some(&mut disc), false).unwrap());
            for direction in [&disc.u, &disc.v, &disc.w] {
                assert_eq!(direction.conts[1], ContinuityType::Discontinuous);
                assert_eq!(direction.min_cont, ContinuityType::Discontinuous);
            }
            assert!(vol.has_discontinuities(&k, None, false).unwrap());
        }
    }

    #[test]
    fn interior_knot_multiplicity_equal_to_degree_is_c0() {
        let k = Kernel::default();
        for degree in 1..=3 {
            let mut knots = vec![0.0; degree + 1];
            knots.extend(std::iter::repeat_n(0.5, degree));
            knots.extend(std::iter::repeat_n(1.0, degree + 1));
            let v = volume([degree; 3], [&knots; 3]);
            let mut disc = Discontinuities3d::new();
            assert!(v
                .has_discontinuities_simple(&k, Some(&mut disc), false)
                .unwrap());
            for direction in [&disc.u, &disc.v, &disc.w] {
                assert_eq!(direction.params, vec![0.0, 0.5, 1.0]);
                assert_eq!(direction.conts[1], ContinuityType::C0);
                assert_eq!(direction.min_cont, ContinuityType::C0);
            }
        }
    }

    #[test]
    fn geometric_path_fails_after_setting_params() {
        let k = &Kernel::default();
        let v = unit_cube();
        let mut d = DirectionDiscontinuities {
            unaligned: false,
            min_cont: ContinuityType::C0,
            params: vec![],
            conts: vec![ContinuityType::C0],
        };
        assert!(v
            .calculate_continuities_simple(k, VolumeParam::V, &mut d, true)
            .is_err());
        assert_eq!(d.params, vec![0.0, 1.0]);
        assert!(d.conts.is_empty());
        assert_eq!(d.min_cont, ContinuityType::CInfinity);
    }

    #[test]
    fn single_knot_fails() {
        let k: &[f64] = &[0.0, 0.0, 1.0, 1.0];
        let z: &[f64] = &[2.0, 2.0, 2.0, 2.0];
        let v = volume([1, 1, 1], [k, k, z]);
        let mut d = DirectionDiscontinuities {
            unaligned: false,
            min_cont: ContinuityType::C0,
            params: vec![],
            conts: vec![],
        };
        let r = v.calculate_continuities_simple(&Kernel::default(), VolumeParam::W, &mut d, false);
        assert!(r.is_err());
        assert_eq!(d.params.len(), 1);
        assert_eq!(d.min_cont, ContinuityType::CInfinity);
    }

    #[test]
    fn has_discontinuities() {
        let k = &Kernel::default();
        let v = unit_cube();
        let mut d = Discontinuities3d::new();
        // representational: a single span has no interior knot, and the end knots are
        // discontinuous, not C0 (WR-49)
        assert!(!v
            .has_discontinuities_simple(k, Some(&mut d), false)
            .unwrap());
        assert_eq!(d.u.conts.len(), 2);
        // geometric: every direction fails, nothing below G1 is reported
        assert!(!v.has_discontinuities_simple(k, Some(&mut d), true).unwrap());
        assert_eq!(d.w.params, vec![0.0, 1.0]);
        assert!(!v.has_discontinuities_simple(k, None, true).unwrap());
    }

    #[test]
    fn sample_knot_lists() {
        let mut k = vec![0.0, 2.0];
        sample_knots(&mut k);
        assert_eq!(k, vec![0.0, 1.0, 2.0]);
        let mut k = vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 10.0];
        sample_knots(&mut k);
        assert_eq!(k.len(), 5);
        assert_eq!(k[4], 10.0);
        assert_eq!(k[2], 5.0);
    }

    #[test]
    fn curve_in_domain() {
        let k = Kernel::default();
        let v = unit_cube();
        let seg = |a: [f64; 3], b: [f64; 3]| {
            Curve::from(Line::from_points(
                Vec3::from_array(a),
                Vec3::from_array(b),
                3,
            ))
        };
        assert!(v
            .is_curve_in_param_domain_simple(&k, &seg([0.1, 0.2, 0.3], [0.9, 0.8, 0.7]))
            .unwrap());
        assert!(!v
            .is_curve_in_param_domain_simple(&k, &seg([2.0, 2.0, 2.0], [3.0, 3.0, 3.0]))
            .unwrap());
        // crossing the boundary: the plane classification says outside
        assert!(!v
            .is_curve_in_param_domain_simple(&k, &seg([0.5, 0.5, 0.5], [1.5, 0.5, 0.5]))
            .unwrap());
    }

    #[test]
    fn wr49_single_span_clamped_volume_ends_and_has_discontinuities() {
        let k_on = Kernel::default();

        let kc: &[f64] = &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let tricubic = volume([3, 3, 3], [kc, kc, kc]);

        for v in [unit_cube(), tricubic] {
            for dir in [VolumeParam::U, VolumeParam::V, VolumeParam::W] {
                let mut out_on = DirectionDiscontinuities {
                    unaligned: true,
                    min_cont: ContinuityType::G1,
                    params: vec![9.0],
                    conts: vec![],
                };
                v.calculate_continuities_simple(&k_on, dir, &mut out_on, false)
                    .unwrap();
                assert!(out_on.unaligned);
                assert_eq!(out_on.params, vec![0.0, 1.0]);
                assert_eq!(
                    out_on.conts,
                    vec![ContinuityType::Discontinuous, ContinuityType::Discontinuous]
                );
                assert_eq!(out_on.min_cont, ContinuityType::CInfinity);
            }

            let mut disc_on = Discontinuities3d::new();
            assert!(!v
                .has_discontinuities_simple(&k_on, Some(&mut disc_on), false)
                .unwrap());
            for dir_disc in [&disc_on.u, &disc_on.v, &disc_on.w] {
                assert_eq!(dir_disc.params, vec![0.0, 1.0]);
                assert_eq!(
                    dir_disc.conts,
                    vec![ContinuityType::Discontinuous, ContinuityType::Discontinuous]
                );
                assert_eq!(dir_disc.min_cont, ContinuityType::CInfinity);
            }
        }
    }

    #[test]
    fn wr49_multi_span_cubic_interior_continuities() {
        let k_on = Kernel::default();

        let klin: &[f64] = &[0.0, 0.0, 1.0, 1.0];
        let ku_smooth: &[f64] = &[0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0];
        let v_smooth = volume([3, 1, 1], [ku_smooth, klin, klin]);

        let mut out = DirectionDiscontinuities {
            unaligned: false,
            min_cont: ContinuityType::C0,
            params: vec![],
            conts: vec![],
        };
        v_smooth
            .calculate_continuities_simple(&k_on, VolumeParam::U, &mut out, false)
            .unwrap();
        assert_eq!(out.params, vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(
            out.conts,
            vec![
                ContinuityType::Discontinuous,
                ContinuityType::C1C2,
                ContinuityType::C1,
                ContinuityType::Discontinuous,
            ]
        );
        assert_eq!(out.min_cont, ContinuityType::C1);
        assert!(!v_smooth
            .has_discontinuities_simple(&k_on, None, false)
            .unwrap());

        // Triple interior knot at u = 3.0 in degree 3 -> true C0 interior crease
        let ku_c0: &[f64] = &[
            0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 4.0, 4.0,
        ];
        let v_c0 = volume([3, 1, 1], [ku_c0, klin, klin]);
        let mut disc = Discontinuities3d::new();
        assert!(v_c0
            .has_discontinuities_simple(&k_on, Some(&mut disc), false)
            .unwrap());
        assert_eq!(disc.u.params, vec![0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            disc.u.conts,
            vec![
                ContinuityType::Discontinuous,
                ContinuityType::C1C2,
                ContinuityType::C1,
                ContinuityType::C0,
                ContinuityType::Discontinuous,
            ]
        );
        assert_eq!(disc.u.min_cont, ContinuityType::C0);
    }

    #[test]
    fn wr49_volume_wrapper() {
        let k_on = Kernel::default();

        let klin: &[f64] = &[0.0, 0.0, 1.0, 1.0];
        let ku_smooth: &[f64] = &[0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0];
        let vol = Volume::new(VolumeKind::BSpline(volume(
            [3, 1, 1],
            [ku_smooth, klin, klin],
        )));

        let mut out = DirectionDiscontinuities {
            unaligned: false,
            min_cont: ContinuityType::C0,
            params: vec![],
            conts: vec![],
        };
        vol.calculate_continuities_simple(&k_on, VolumeParam::U, &mut out, false)
            .unwrap();
        assert_eq!(
            out.conts,
            vec![
                ContinuityType::Discontinuous,
                ContinuityType::C1C2,
                ContinuityType::C1,
                ContinuityType::Discontinuous,
            ]
        );
        assert_eq!(out.min_cont, ContinuityType::C1);

        let mut disc = Discontinuities3d::new();
        assert!(!vol
            .has_discontinuities_simple(&k_on, Some(&mut disc), false)
            .unwrap());
        assert!(!vol
            .has_discontinuities(&k_on, Some(&mut disc), false)
            .unwrap());

        // Single unique knot in W still fails with SM_ERR after writing params
        let kz: &[f64] = &[2.0, 2.0, 2.0, 2.0];
        let v_deg = volume([1, 1, 1], [klin, klin, kz]);
        let mut out_deg = DirectionDiscontinuities {
            unaligned: true,
            min_cont: ContinuityType::C0,
            params: vec![],
            conts: vec![ContinuityType::C0],
        };
        let err = v_deg
            .calculate_continuities_simple(&k_on, VolumeParam::W, &mut out_deg, false)
            .unwrap_err();
        assert_eq!(err.sm_status(), Some(SM_ERR));
        assert!(out_deg.unaligned);
        assert_eq!(out_deg.params, vec![2.0]);
        assert!(out_deg.conts.is_empty());
        assert_eq!(out_deg.min_cont, ContinuityType::CInfinity);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
