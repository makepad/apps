
    use super::*;
    use crate::nurbs::math::NOW;

    fn cp(x: f64, y: f64, z: f64, w: f64) -> CPoint {
        CPoint::new(x, y, z, w)
    }

    fn quarter() -> Curve {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        Curve::new(
            vec![
                cp(1.0, 0.0, 0.0, 1.0),
                cp(s, s, 0.0, s),
                cp(0.0, 1.0, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    fn cubic() -> Curve {
        Curve::new(
            vec![
                cp(0.0, 0.0, 0.0, NOW),
                cp(1.0, 2.0, 0.0, NOW),
                cp(2.0, -1.0, 1.0, NOW),
                cp(3.0, 1.0, 0.0, NOW),
                cp(4.0, 0.0, 2.0, NOW),
            ],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn tolerance_kind_flags_round_trip() {
        for k in [ToleranceKind::Absolute, ToleranceKind::Relative] {
            assert_eq!(ToleranceKind::from_flag(k.flag()), Some(k));
        }
        assert_eq!(ToleranceKind::from_flag(3), None);
    }

    #[test]
    fn closest_point_on_quarter_circle() {
        let c = quarter();
        let p = Vec3::new(2.0, 2.0, 0.0);
        let (u, q) = c.closest_pt(p, 0.2, 1e-10, 1e-10).unwrap();
        let s = std::f64::consts::FRAC_1_SQRT_2;
        assert!((q.x - s).abs() < 1e-9 && (q.y - s).abs() < 1e-9);
        assert!((u - 0.5).abs() < 1e-9);
    }

    #[test]
    fn closest_point_clamps_and_reports_best() {
        let c = cubic();
        let s = c
            .closest_pt_search(Vec3::new(-5.0, 0.0, 0.0), 0.5, 1e-12, 1e-12, ITER_LIMIT)
            .unwrap();
        let (u, _) = s.best.unwrap();
        assert_eq!(u, 0.0);
        let s = c
            .closest_pt_search(Vec3::new(2.0, 5.0, 0.0), 0.5, 1e-14, 1e-14, 0)
            .unwrap();
        assert!(s.best.is_none());
        assert!(matches!(
            s.error.as_ref().and_then(SolidError::nurbs_failure),
            Some(NurbsFailure::NotConverged)
        ));
        assert!(c
            .closest_pt(Vec3::ZERO, 2.0, 1e-9, 1e-9)
            .is_err_and(|e| matches!(
                e.nurbs_failure(),
                Some(NurbsFailure::ParameterOutside { .. })
            )));
    }

    #[test]
    fn arc_length_of_circle_line_and_freeform() {
        let c = quarter();
        let l = c
            .arc_length(0.0, 1.0, 1e-9, ToleranceKind::Absolute)
            .unwrap();
        assert!((l - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert_eq!(
            c.arc_length(0.3, 0.3, 1e-9, ToleranceKind::Absolute),
            Ok(0.0)
        );
        let line = Curve::new(
            vec![cp(0.0, 0.0, 0.0, NOW), cp(3.0, 4.0, 0.0, NOW)],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert_eq!(
            line.arc_length(0.0, 1.0, 1e-6, ToleranceKind::Relative),
            Ok(5.0)
        );
        let k = cubic();
        let a = k
            .arc_length(0.0, 1.0, 1e-8, ToleranceKind::Relative)
            .unwrap();
        let b = k
            .arc_length(0.0, 1.0, 1e-10, ToleranceKind::Absolute)
            .unwrap();
        assert!((a - b).abs() < 1e-6 && a > 4.0);
        assert!(k
            .arc_length(0.6, 0.2, 1e-8, ToleranceKind::Absolute)
            .is_err());
    }

    #[test]
    fn polyline_vertices_lie_on_curve() {
        let k = cubic();
        let pl = k
            .approx_with_polyline(1e-3, ToleranceKind::Absolute)
            .unwrap();
        assert_eq!(pl.points.len(), pl.params.len());
        assert!(pl.points.len() > 4);
        assert_eq!(pl.params.first(), Some(&0.0));
        assert_eq!(pl.params.last(), Some(&1.0));
        assert!(pl.params.contains(&0.5));
        for (p, &u) in pl.points.iter().zip(&pl.params) {
            let q = k.eval(u, Side::Left).unwrap();
            assert!(dist_pt_pt(*p, q) < 1e-12);
        }
        let rel = k
            .approx_with_polyline(1e-4, ToleranceKind::Relative)
            .unwrap();
        assert!(rel.points.len() >= pl.points.len());
    }

    #[test]
    fn polyline_of_degree_one_is_its_polygon() {
        let c = Curve::new(
            vec![
                cp(0.0, 0.0, 0.0, NOW),
                cp(1.0, 0.0, 0.0, NOW),
                cp(1.0, 1.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        )
        .unwrap();
        let pl = c
            .approx_with_polyline(0.1, ToleranceKind::Absolute)
            .unwrap();
        assert_eq!(pl.params, vec![0.0, 0.5, 1.0]);
        assert_eq!(pl.points.len(), 3);
    }

    #[test]
    fn polyline_zero_tolerance_gives_up() {
        let k = quarter();
        assert!(matches!(
            k.approx_with_polyline(0.0, ToleranceKind::Absolute),
            Err(SolidError::NotConverged { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
