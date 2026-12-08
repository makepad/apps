
    use super::*;
    use crate::nurbs::math::NOW;

    fn line_crv(a: Vec3, b: Vec3) -> Curve {
        let pw = vec![CPoint::from_point(a), CPoint::from_point(b)];
        Curve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap()
    }

    fn plane(n: usize) -> Surface {
        let net = (0..=n)
            .map(|i| {
                (0..=n)
                    .map(|j| CPoint::new(i as f64, j as f64, 0.0, NOW))
                    .collect()
            })
            .collect();
        let mut k = vec![0.0; n + 1];
        k.extend(vec![1.0; n + 1]);
        Surface::new(net, n, n, k.clone(), k).unwrap()
    }

    #[test]
    fn vector_field_strip_left_and_top() {
        let cur = line_crv(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let vf = line_crv(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0));
        let s = cross_boundary_derivs_vector_field(&cur, &vf, Boundary::Left).unwrap();
        assert_eq!(s.degrees(), (1, 1));
        assert_eq!(s.cpt(1, 1).unwrap().to_euclid(), Vec3::new(2.0, 1.0, 0.0));
        let s = cross_boundary_derivs_vector_field(&cur, &vf, Boundary::Top).unwrap();
        assert_eq!(s.cpt(0, 0).unwrap().to_euclid(), Vec3::new(-1.0, 0.0, 0.0));
        assert_eq!(s.cpt(0, 1).unwrap().to_euclid(), Vec3::new(0.0, 0.0, 0.0));
    }

    #[test]
    fn vector_field_knot_mismatch() {
        let cur = line_crv(Vec3::ZERO, Vec3::X);
        let vf = Curve::new(
            vec![CPoint::from_point(Vec3::X), CPoint::from_point(Vec3::Y)],
            1,
            vec![0.0, 0.0, 2.0, 2.0],
        )
        .unwrap();
        let e = cross_boundary_derivs_vector_field(&cur, &vf, Boundary::Left).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Input)));
    }

    #[test]
    fn unbounded_extends_plane() {
        let s = plane(2);
        let mut ext = None;
        let d =
            eval_pt_derivs_unbounded(&s, 1.5, -0.25, 1, ExtendContinuity::G1, &mut ext).unwrap();
        assert!(ext.is_some());
        let p = d[0][0];
        assert!(
            (p.x - 3.0).abs() < 1e-9 && (p.y + 0.5).abs() < 1e-9,
            "{p:?}"
        );
        // Inside the domain the original surface is still evaluated directly.
        let mut none = None;
        let d = eval_pt_derivs_unbounded(&s, 0.5, 0.5, 0, ExtendContinuity::G1, &mut none).unwrap();
        assert!(none.is_none());
        assert_eq!(d[0][0], Vec3::new(1.0, 1.0, 0.0));
        let e = eval_pt_derivs_unbounded(&s, 2e12, 0.5, 0, ExtendContinuity::G1, &mut none);
        assert!(e.is_err());
    }

    #[test]
    fn max_deriv_of_plane_is_zero() {
        let m = offset_get_max_deriv(&plane(2), 1.0).unwrap();
        assert_eq!(m, MaxSecondDerivs::default());
    }

    #[test]
    fn skin_spine_ends_straight() {
        let mut profiles: Vec<Curve> = (0..3)
            .map(|i| {
                let z = f64::from(i);
                line_crv(Vec3::new(0.0, 0.0, z), Vec3::new(1.0, 0.0, z))
            })
            .collect();
        let spine = line_crv(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0));
        let opts = SkinSpineOptions {
            make_compatible: false,
            align: None,
            derivs: SkinDerivs::Ends,
            degree: 3,
            dir: Direction::U,
        };
        let s = create_skin_spine(&mut profiles, &spine, &[0.0, 0.5, 1.0], &opts).unwrap();
        assert_eq!(s.degrees(), (3, 1));
        assert_eq!(s.u_knots().len(), (2 + 2) + 3 + 2);
        let p = s.eval(0.5, 0.5, Side::Left, Side::Left).unwrap();
        assert!(
            (p.z - 1.0).abs() < 1e-9 && (p.x - 0.5).abs() < 1e-9,
            "{p:?}"
        );
        let opts = SkinSpineOptions {
            derivs: SkinDerivs::All,
            degree: 4,
            ..opts
        };
        let e = create_skin_spine(&mut profiles, &spine, &[0.0, 0.5, 1.0], &opts).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Input)));
    }

    #[test]
    fn absurd_subdivision_is_an_error() {
        // fuzz (nlib.srf_adv_p1 fuzz00596, fuzz01129): `k * (subdiv + 1)` overflowed
        // and sized the alignment parameters.
        let mut profiles = vec![
            line_crv(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
            line_crv(Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 1.0)),
        ];
        let spine = line_crv(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        for subdiv in [usize::MAX, i64::MAX as usize] {
            let opts = SkinSpineOptions {
                make_compatible: false,
                align: Some(SpineAlignment {
                    z0: Vec3::new(1.0, 0.0, 0.0),
                    subdiv,
                }),
                derivs: SkinDerivs::None,
                degree: 1,
                dir: Direction::V,
            };
            assert!(create_skin_spine(&mut profiles, &spine, &[0.0, 1.0], &opts).is_err());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
