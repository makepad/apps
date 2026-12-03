
    use super::*;
    use crate::nurbs::math::NOW;

    fn section(z: f64, r: f64) -> Curve {
        let pts = (0..4)
            .map(|j| CPoint::new(f64::from(j), r * f64::from(j % 2), z, NOW))
            .collect();
        Curve::new(pts, 2, vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0]).unwrap()
    }

    fn sections() -> Vec<Curve> {
        (0..4)
            .map(|i| section(2.0 * f64::from(i), 0.5 + 0.1 * f64::from(i)))
            .collect()
    }

    #[test]
    fn interpolates_cross_sections() {
        for dir in [Direction::U, Direction::V] {
            let mut cs = sections();
            let mut opt = SkinBoundaryOptions {
                deg: 3,
                dir,
                cmp: true,
                ..SkinBoundaryOptions::default()
            };
            let s = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
            let (u, v) = if dir == Direction::U {
                (1.0, 0.25)
            } else {
                (0.25, 1.0)
            };
            let p = s.eval(u, v, Side::Left, Side::Left).unwrap();
            let q = cs[3].eval(0.25, Side::Left).unwrap();
            assert!((p - q).length() < 1e-9, "{dir:?}");
        }
    }

    #[test]
    fn derivative_strips_add_rows() {
        let mut cs = sections();
        let strip = |c: &Curve, sgn: f64| {
            let row: Vec<CPoint> = c.cpts().to_vec();
            let off: Vec<CPoint> = row
                .iter()
                .map(|p| CPoint::new(p.x, p.y, p.z + sgn, NOW))
                .collect();
            let net = if sgn < 0.0 {
                vec![off, row]
            } else {
                vec![row, off]
            };
            Surface::new(net, 1, 2, vec![0.0, 0.0, 1.0, 1.0], c.knots().to_vec()).unwrap()
        };
        let d0 = strip(&cs[0], -1.0);
        let d1 = strip(&cs[3], 1.0);
        for cnt in [BoundaryContinuity::C1, BoundaryContinuity::G1] {
            let mut opt = SkinBoundaryOptions {
                der: Some([Some(d0.clone()), Some(d1.clone())]),
                cnt: [cnt; 2],
                deg: 3,
                ..SkinBoundaryOptions::default()
            };
            let s = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap();
            assert_eq!(s.n(), 5);
        }
    }

    #[test]
    fn rejects_bad_input() {
        let mut cs = sections();
        let rail = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 0.0, 6.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let mut opt = SkinBoundaryOptions {
            rail: Some([Some(rail), None]),
            deg: 1,
            ..SkinBoundaryOptions::default()
        };
        let e = create_skin_srf_boundary_continuity(&mut cs, &mut opt).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Input)));
        let mut opt = SkinBoundaryOptions {
            deg: 5,
            ..SkinBoundaryOptions::default()
        };
        assert!(create_skin_srf_boundary_continuity(&mut cs, &mut opt).is_err());
        assert!(create_skin_srf_boundary_continuity(&mut [], &mut opt).is_err());
        assert_eq!(BoundaryContinuity::from_flag(7), BoundaryContinuity::G1);
        assert_eq!(BoundaryContinuity::C1.flag(), 1);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
