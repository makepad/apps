
    use super::*;

    fn cp(x: f64, y: f64, z: f64, w: f64) -> CPoint {
        CPoint::new(x, y, z, w)
    }

    /// Unit quarter circle in the xy plane (rational quadratic Bezier).
    fn quarter() -> Curve {
        let w = 0.5_f64.sqrt();
        Curve::new(
            vec![
                cp(1.0, 0.0, 0.0, 1.0),
                cp(w, w, 0.0, w),
                cp(0.0, 1.0, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    /// Full unit circle from four quarter arcs.
    fn full_circle() -> Curve {
        let w = 0.5_f64.sqrt();
        let pts = [
            (1.0, 0.0, 1.0),
            (w, w, w),
            (0.0, 1.0, 1.0),
            (-w, w, w),
            (-1.0, 0.0, 1.0),
            (-w, -w, w),
            (0.0, -1.0, 1.0),
            (w, -w, w),
            (1.0, 0.0, 1.0),
        ];
        Curve::new(
            pts.iter().map(|&(x, y, w)| cp(x, y, 0.0, w)).collect(),
            2,
            vec![
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ],
        )
        .unwrap()
    }

    /// Cubic with collinear control points.
    fn line3() -> Curve {
        Curve::new(
            (0..4)
                .map(|i| cp(f64::from(i), 2.0 * f64::from(i), 0.0, NOW))
                .collect(),
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap()
    }

    #[test]
    fn eval_and_derivs_on_circle() {
        let c = quarter();
        let p = c.eval(0.5, Side::Left).unwrap();
        assert!((p.length() - 1.0).abs() < 1e-14);
        let d = c.derivs(0.5, Side::Left, 2).unwrap();
        assert_eq!(d.len(), 3);
        // Different algorithms (A4.1 vs A2.3 + quotient rule): equal to rounding.
        assert!((d[0] - p).length() < 1e-15);
        // The tangent is perpendicular to the radius.
        assert!(d[1].dot(p).abs() < 1e-12);
        assert_eq!(
            c.eval(2.0, Side::Left).unwrap_err(),
            SolidError::nurbs(
                "nurbs::crv_nurb::Curve::eval",
                NurbsFailure::ParameterOutside {
                    parameter: 2.0,
                    lo: 0.0,
                    hi: 1.0
                }
            )
        );
        assert_eq!(
            c.eval(2.0, Side::Left).unwrap_err().to_string(),
            "nurbs::crv_nurb::Curve::eval: parameter 2 is outside the domain [0, 1]"
        );
        assert!(matches!(
            c.derivs(0.5, Side::Left, 5),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::DerivativeOrder { .. }))
        ));
    }

    #[test]
    fn curvature_of_unit_circle_is_one() {
        let c = quarter();
        let k = c.eval_curvature(0.3, Side::Left, true).unwrap();
        assert!((k.kappa - 1.0).abs() < 1e-12);
        let (center, normal) = k.circle.unwrap();
        assert!(center.length() < 1e-12);
        assert!((normal.z.abs() - 1.0).abs() < 1e-12);
        let f = c.eval_frenet_frame(0.3, Side::Left).unwrap();
        assert!((f.normal.dot(f.tangent)).abs() < 1e-12);
        assert!(c.curvature_deriv(0.3, Side::Left).unwrap().abs() < 1e-9);
    }

    #[test]
    fn greville() {
        let u = [0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0];
        assert_eq!(greville_abscissa(&u, 2, 0).unwrap(), 0.0);
        assert_eq!(greville_abscissa(&u, 2, 1).unwrap(), 0.5);
        assert_eq!(greville_abscissa(&u, 2, 2).unwrap(), 1.5);
        assert!(greville_abscissa(&u, 0, 0).is_err());
        assert!(greville_abscissa(&u, 2, 5).is_err());
    }

    #[test]
    fn reverse_forms_agree() {
        let c = full_circle();
        let r = c.reversed().unwrap();
        let mut ri = c.clone();
        ri.reverse().unwrap();
        assert_eq!(r, ri);
        assert_eq!(r.cpts()[1], c.cpts()[7]);
        let mut back = r.clone();
        back.reverse().unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn type_recognition() {
        assert!(matches!(
            full_circle().get_type(1e-6).unwrap(),
            CurveType::Circle { angle, .. } if angle == 360.0
        ));
        match quarter().get_type(1e-6).unwrap() {
            CurveType::Circle { radius, angle, .. } => {
                assert!((radius - 1.0).abs() < 1e-9);
                assert!((angle - 90.0).abs() < 1e-9);
            }
            t => panic!("not a circle: {t:?}"),
        }
        assert!(matches!(
            line3().get_type(1e-6).unwrap(),
            CurveType::Line { .. }
        ));
    }

    #[test]
    fn linear_segments() {
        let segs = line3().linear_segs(1e-6).unwrap();
        assert_eq!(
            segs,
            vec![LinearSeg {
                start: 0.0,
                end: 1.0,
                linear: true
            }]
        );
        assert!(!quarter().linear_segs(1e-6).unwrap()[0].linear);
        assert!(line_from_pt_and_vector(Vec3::ZERO, Vec3::X)
            .unwrap()
            .linear_segs(1e-6)
            .is_err());
    }

    #[test]
    fn degen_segments_need_arc_length() {
        assert!(quarter().degen_segs(1e-6).unwrap().is_empty());
        let pt = Curve::new(
            vec![cp(1.0, 1.0, 1.0, NOW); 4],
            3,
            vec![0.0; 4].into_iter().chain([1.0; 4]).collect(),
        )
        .unwrap();
        assert_eq!(pt.degen_segs(1e-6).unwrap(), vec![(0.0, 1.0)]);
    }

    #[test]
    fn closure_and_extents() {
        let c = full_circle();
        assert!(c.is_closed_continuity(2, &[1e-9, 1e-6, 1e-6]).unwrap());
        assert!(!quarter().is_closed_continuity(0, &[1e-9]).unwrap());
        assert!(c.is_closed_continuity(3, &[]).is_err());
        let b = c.bbox().unwrap();
        assert_eq!((b.xl, b.xr, b.yb, b.yt), (-1.0, 1.0, -1.0, 1.0));
        let mm = c.min_max_weights_and_pts();
        assert_eq!((mm.wmin, mm.wmax, mm.pmax), (0.5_f64.sqrt(), 1.0, 0.0));
        assert_eq!(line3().min_max_weights_and_pts().wmin, NOW);
        let (_, mag) = line3().max_pos_vector();
        assert_eq!(mag, 45.0_f64.sqrt());
    }

    #[test]
    fn maps() {
        let mut c = line3();
        c.translate(Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(c.cpts()[0].x, 1.0);
        c.scale(Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0));
        assert_eq!(c.cpts()[1].y, 4.0);
        let q = quarter()
            .project_onto_plane(
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::Z,
                Vec3::Z,
                Projection::Parallel,
            )
            .unwrap();
        assert!(q.cpts().iter().all(|p| p.z == p.w));
        assert!(quarter()
            .project_onto_plane(Vec3::ZERO, Vec3::Z, Vec3::X, Projection::Parallel)
            .is_err());
        let mut r = quarter();
        r.reparam(2.0, 4.0).unwrap();
        assert_eq!(r.knots(), &[2.0, 2.0, 2.0, 4.0, 4.0, 4.0]);
    }

    /// Fuzz regression: a huge degree overflowed the index arithmetic of
    /// `get_type` and `linear_segs`.
    #[test]
    fn huge_degree_is_an_error() {
        let c = quarter();
        for p in [1usize << 31, i64::MAX as usize, usize::MAX] {
            let h = Curve::new(c.cpts().to_vec(), p, c.knots().to_vec()).unwrap();
            let r = h.get_type(1e-6);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
            let r = h.linear_segs(1e-6);
            assert!(matches!(r, Err(SolidError::InvalidInput { .. })), "{r:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
