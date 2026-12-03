
    use super::*;
    use crate::math::Vec2;
    use crate::surface::plane::Plane;

    #[test]
    fn an_inconclusive_contact_comparison_uses_the_distance_check() {
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let surface = Surface::from(Plane::new(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        let mut si =
            SurfaceIntersector::new(&k, &surface, &domain, &surface, &domain, false).unwrap();
        si.this_approx_tol_3d = 1e-6;
        let mut search = Search {
            si: &si,
            contacts: Vec::new(),
            identities: None,
            num_curves_in: 0,
            gap_tol: 0.0,
        };
        let mut out = InteriorCurves::default();
        let mut caches = DropPointCaches::default();
        // Coplanar samples give a singular stationary Jacobian. The distance
        // check merges the first two and keeps the far one.
        for x in [0.0, 5e-5, 0.1] {
            let uv = Point2::new(x, 0.0);
            search
                .accept(&k, uv, uv, 0.0, &mut out, &mut caches)
                .unwrap();
        }
        assert_eq!(out.curve_types, [TsectCurveType::Touching; 2]);
    }

    #[test]
    fn solve4_solves_and_rejects_singular() {
        let a = [
            [4.0, 1.0, 0.0, 0.0],
            [1.0, 3.0, 1.0, 0.0],
            [0.0, 1.0, 2.0, 1.0],
            [0.0, 0.0, 1.0, 5.0],
        ];
        let x = tp_solve4(a, [1.0, 2.0, 3.0, 4.0]).unwrap();
        for (row, b) in a.iter().zip([1.0, 2.0, 3.0, 4.0]) {
            let r: f64 = row.iter().zip(&x).map(|(a, x)| a * x).sum();
            assert!((r - b).abs() < 1e-12);
        }
        let mut s = a;
        s[3] = s[2];
        assert!(tp_solve4(s, [1.0; 4]).is_none());
    }

    #[test]
    fn cpp_min_max_keep_operand_order() {
        assert_eq!(cpp_min(1.0, f64::NAN), 1.0);
        assert_eq!(cpp_max(-1.0, f64::NAN), -1.0);
        assert_eq!(cpp_max(-1.0, cpp_min(1.0, 0.5)), 0.5);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
