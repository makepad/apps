
    use super::*;
    use crate::curve::curve::p2::BSPLINE_CURVE_TYPE;
    use crate::curve::curve::CurveKind;
    use crate::curve::line::Line;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW, NOZ};

    fn patch() -> BSplineSurface {
        BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(0.0, 3.0, 0.0),
            Point3::new(2.0, 3.0, 1.0),
        )
        .unwrap()
    }

    fn line_curve(a: Point3, b: Point3) -> Curve {
        Curve::from(BSplineCurve::create_line_segment(3, a, b).unwrap())
    }

    fn cbs() -> CurveBoundedSurface {
        CurveBoundedSurface::new(
            Surface::from(patch()),
            vec![line_curve(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
            )],
            vec![line_curve(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )],
            true,
        )
        .unwrap()
    }

    #[test]
    fn types() {
        let s = Surface::from(cbs());
        assert_eq!(s.type_code(), TYPE);
        assert_eq!(s.type_string(), TYPE_STRING);
        assert_eq!(s.class_string(), CLASS_STRING);
        assert!(s.is_kind_of(TYPE).unwrap());
        assert!(s.is_kind_of(surface_p2::TYPE).unwrap());
        assert!(!s.is_kind_of(BSplineSurface::TYPE).unwrap());
        assert!(!is_kind_of(BSPLINE_CURVE_TYPE));
    }

    #[test]
    fn passes_evaluation_to_basis() {
        let k = &Kernel::default();
        let b = patch();
        let c = cbs();
        let s = Surface::from(c.clone());
        assert_eq!(s.natural_uv_domain_if_built(), b.natural_uv_domain());
        let uv = Point2::new(0.25, 0.5);
        assert_eq!(
            s.evaluate_point(k, uv).unwrap(),
            b.evaluate_point(uv).unwrap()
        );
        let f = EvaluateFlags::default();
        assert_eq!(
            s.evaluate(k, uv, 1, 1, f).unwrap(),
            b.evaluate(uv, 1, 1, f).unwrap()
        );
        // base-class defaults for what the class does not override
        assert_eq!(
            s.degree(crate::nurbs::b_spline_surface::SurfParamType::U),
            surface_p2::base_degree()
        );
        assert!(s.copy(&Kernel::default()).is_err());
        assert_eq!(
            c.evaluate_normal(k, uv, Side::Left, Side::Left).unwrap(),
            Surface::from(b.clone())
                .evaluate_normal(k, uv, Side::Left, Side::Left)
                .unwrap()
        );
        assert_eq!(
            c.evaluate_step_point(k, uv).unwrap(),
            b.evaluate_point(uv).unwrap()
        );
    }

    #[test]
    fn equality() {
        let k = &Kernel::default();
        let c = cbs();
        let s = Surface::from(c.clone());
        let SurfaceKind::CurveBounded(inner) = s.kind() else {
            panic!("kind");
        };
        assert!(inner.approx_eq(k, &s).unwrap());
        assert!(c.approx_eq(k, &s).unwrap());
        assert_eq!(c.boundaries_3d().len(), 1);
        assert_eq!(c.boundaries_uv().len(), 1);
        assert!(c.implicit_outer());
        c.set_context();
    }

    fn surface_text() -> String {
        // bilinear patch, version 30 layout
        "1 1\n1 1\n0\n0 0 0\n0 3 0\n2 0 0\n2 3 1\n0\n0\n1\n1\n0\n0\n1\n1\n".to_string()
    }

    fn curve_text(dim: u64) -> String {
        let pts = if dim == 2 {
            "0 0\n1 0\n"
        } else {
            "0 0 0\n2 0 0\n"
        };
        format!(
            "Object Type {BSPLINE_CURVE_TYPE}\nCurve Dim {dim}\n1\n1\n0\n{dim}\n{pts}0\n0\n1\n1\n"
        )
    }

    fn reader(text: &str) -> DatabaseReader {
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        db
    }

    #[test]
    fn read_ascii() {
        let k = Kernel::default();
        let text = format!(
            "1 n3d\n1 nuv\n1 implicit\n basis\nObject Type {}\n{}{}{}",
            BSplineSurface::TYPE,
            surface_text(),
            curve_text(3),
            curve_text(2)
        );
        let s = CurveBoundedSurface::read_from_db(&k, &mut reader(&text), 30).unwrap();
        assert_eq!(s.boundaries_3d().len(), 1);
        assert_eq!(s.boundaries_uv().len(), 1);
        assert_eq!(s.boundaries_uv()[0].dim(), 2);
        // the stream's implicit-outer line says 1 (WR-43: upstream drops it)
        assert!(s.implicit_outer());
        assert_eq!(s.basis().type_code(), BSplineSurface::TYPE);

        // through the surface dispatch
        let r = Surface::read_from_db(&k, TYPE, &mut reader(&text), 30).unwrap();
        assert_eq!(r.type_code(), TYPE);
    }

    /// WR-43: a UV boundary is read with its own type header, so a record without 3D
    /// boundaries reads (upstream reads it with type 0 and fails with `SM_ERR`).
    #[test]
    fn read_uv_without_3d_uses_its_own_type() {
        let k = Kernel::default();
        let text = format!(
            "0\n1\n0\n\nObject Type {}\n{}{}",
            BSplineSurface::TYPE,
            surface_text(),
            curve_text(2)
        );
        let s = CurveBoundedSurface::read_from_db(&k, &mut reader(&text), 30).unwrap();
        assert!(s.boundaries_3d().is_empty());
        assert_eq!(s.boundaries_uv().len(), 1);
        assert_eq!(s.boundaries_uv()[0].dim(), 2);
        assert!(!s.implicit_outer());
    }

    #[test]
    fn read_rejects_huge_counts_and_deep_nesting() {
        let k = Kernel::default();
        let text = format!(
            "99999999\n0\n0\n\nObject Type {}\n{}",
            BSplineSurface::TYPE,
            surface_text()
        );
        assert!(CurveBoundedSurface::read_from_db(&k, &mut reader(&text), 30).is_err());

        let deep = format!("0\n0\n0\n\nObject Type {TYPE}\n").repeat(200);
        assert!(CurveBoundedSurface::read_from_db(&k, &mut reader(&deep), 30).is_err());
    }

    fn analytic_line_2d(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_line_segment(2, a, b, None).unwrap())
    }

    fn analytic_line_3d(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_line_segment(3, a, b, None).unwrap())
    }

    fn quadratic_bspline_2d() -> Curve {
        let nurb = NurbCurve::new(
            vec![
                CPoint::new(0.125, 0.25, NOZ, NOW),
                CPoint::new(0.5, 0.75, NOZ, NOW),
                CPoint::new(0.875, 0.25, NOZ, NOW),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        Curve::from(BSplineCurve::from_nurb(nurb, 2, false))
    }

    fn write_cbs_bytes(cbs: &CurveBoundedSurface, file_type: FileType, version: u64) -> Vec<u8> {
        let mut db = DatabaseWriter::open_for_write(file_type);
        cbs.write_to_db(&mut db, version).unwrap();
        db.into_bytes()
    }

    fn write_polymorphic_surface_bytes(
        cbs: &CurveBoundedSurface,
        file_type: FileType,
        version: u64,
    ) -> Vec<u8> {
        let mut db = DatabaseWriter::open_for_write(file_type);
        db.write_type(cbs.type_code(), None);
        cbs.write_to_db(&mut db, version).unwrap();
        db.into_bytes()
    }

    fn reader_bytes(bytes: &[u8], file_type: FileType) -> DatabaseReader {
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes.to_vec(), file_type);
        db
    }

    fn assert_curves_match_points(k: &Kernel, got: &Curve, want: &Curve) {
        assert_eq!(got.type_code(), want.type_code());
        assert_eq!(got.dim(), want.dim());
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let p_got = got.evaluate_point(k, t).unwrap();
            let p_want = want.evaluate_point(k, t).unwrap();
            assert!(
                (p_got - p_want).length() < 1.0e-12,
                "t={t}: got {p_got:?}, want {p_want:?}"
            );
        }
    }

    #[test]
    fn wr43_uv_only_and_implicit_outer_round_trip_ascii_and_binary() {
        let k_opt = Kernel::default();
        let uv_line = analytic_line_2d(Point3::new(0.25, 0.5, 0.0), Point3::new(0.75, 0.5, 0.0));
        let uv_bspline = quadratic_bspline_2d();

        for (is_line, uv_curve) in [(true, uv_line), (false, uv_bspline)] {
            let orig = CurveBoundedSurface::new(
                Surface::from(patch()),
                Vec::new(),
                vec![uv_curve.clone()],
                true,
            )
            .unwrap();

            for version in [30_u64, 42_u64] {
                for file_type in [FileType::Ascii, FileType::Binary] {
                    let raw = write_cbs_bytes(&orig, file_type, version);
                    let poly = write_polymorphic_surface_bytes(&orig, file_type, version);

                    // WR-43: the UV curve is dispatched on `luv_type` and `implicit_outer
                    // == true` is kept (pinned C++: 0 3D curves leave `l3d_type == 0`, so
                    // UV dispatch fails with `SM_ERR`).
                    let got = CurveBoundedSurface::read_from_db(
                        &k_opt,
                        &mut reader_bytes(&raw, file_type),
                        version,
                    )
                    .unwrap();
                    assert!(got.boundaries_3d().is_empty());
                    assert_eq!(got.boundaries_uv().len(), 1);
                    assert!(got.implicit_outer());
                    assert_eq!(got.basis().type_code(), BSplineSurface::TYPE);
                    assert_eq!(got.boundaries_uv()[0].dim(), 2);
                    if is_line {
                        assert!(matches!(got.boundaries_uv()[0].kind(), CurveKind::Line(_)));
                    } else {
                        assert!(matches!(
                            got.boundaries_uv()[0].kind(),
                            CurveKind::BSpline(_)
                        ));
                    }
                    assert_curves_match_points(&k_opt, &got.boundaries_uv()[0], &uv_curve);

                    // Polymorphic `Surface::read_from_db` forwards `k: &Kernel`.
                    let mut poly_opt_db = reader_bytes(&poly, file_type);
                    let ty_opt = poly_opt_db.read_type(false).unwrap().type_code.unwrap();
                    assert_eq!(ty_opt, TYPE);
                    let got_surface =
                        Surface::read_from_db(&k_opt, ty_opt, &mut poly_opt_db, version).unwrap();
                    let SurfaceKind::CurveBounded(inner) = got_surface.kind() else {
                        panic!("expected CurveBounded");
                    };
                    assert!(inner.boundaries_3d().is_empty());
                    assert_eq!(inner.boundaries_uv().len(), 1);
                    assert!(inner.implicit_outer());
                    assert_curves_match_points(&k_opt, &inner.boundaries_uv()[0], &uv_curve);
                }
            }
        }
    }

    #[test]
    fn wr43_mismatched_3d_and_uv_curve_types_and_implicit_false() {
        let k_opt = Kernel::default();

        // Case 1: 3D BSplineCurve + 2D Line UV boundary.
        let bspline_3d = line_curve(Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0));
        let line_2d = analytic_line_2d(Point3::new(0.25, 0.5, 0.0), Point3::new(0.75, 0.5, 0.0));
        for implicit_outer in [true, false] {
            let orig = CurveBoundedSurface::new(
                Surface::from(patch()),
                vec![bspline_3d.clone()],
                vec![line_2d.clone()],
                implicit_outer,
            )
            .unwrap();
            for file_type in [FileType::Ascii, FileType::Binary] {
                let raw = write_cbs_bytes(&orig, file_type, 30);
                let poly = write_polymorphic_surface_bytes(&orig, file_type, 30);

                // (pinned C++ reads the 2D `Line` record as `BSPLINE_CURVE_TYPE` and fails)
                let got = CurveBoundedSurface::read_from_db(
                    &k_opt,
                    &mut reader_bytes(&raw, file_type),
                    30,
                )
                .unwrap();
                assert_eq!(got.boundaries_3d().len(), 1);
                assert_eq!(got.boundaries_uv().len(), 1);
                assert!(matches!(
                    got.boundaries_3d()[0].kind(),
                    CurveKind::BSpline(_)
                ));
                assert!(matches!(got.boundaries_uv()[0].kind(), CurveKind::Line(_)));
                assert_curves_match_points(&k_opt, &got.boundaries_3d()[0], &bspline_3d);
                assert_curves_match_points(&k_opt, &got.boundaries_uv()[0], &line_2d);
                assert_eq!(got.implicit_outer(), implicit_outer);

                let mut poly_db = reader_bytes(&poly, file_type);
                let ty = poly_db.read_type(false).unwrap().type_code.unwrap();
                let got_poly = Surface::read_from_db(&k_opt, ty, &mut poly_db, 30).unwrap();
                let SurfaceKind::CurveBounded(inner) = got_poly.kind() else {
                    panic!("expected CurveBounded");
                };
                assert!(matches!(
                    inner.boundaries_uv()[0].kind(),
                    CurveKind::Line(_)
                ));
                assert_eq!(inner.implicit_outer(), implicit_outer);
            }
        }

        // Case 2: 3D Line + 2D quadratic BSplineCurve UV boundary.
        let line_3d = analytic_line_3d(Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0));
        let bspline_2d = quadratic_bspline_2d();
        for implicit_outer in [true, false] {
            let orig = CurveBoundedSurface::new(
                Surface::from(patch()),
                vec![line_3d.clone()],
                vec![bspline_2d.clone()],
                implicit_outer,
            )
            .unwrap();
            for file_type in [FileType::Ascii, FileType::Binary] {
                let raw = write_cbs_bytes(&orig, file_type, 30);
                let poly = write_polymorphic_surface_bytes(&orig, file_type, 30);

                // (pinned C++ misreads the 2D `BSplineCurve` record as `Line::TYPE`,
                // leaving its failed base 3D, and drops `implicit_outer`)
                let got = CurveBoundedSurface::read_from_db(
                    &k_opt,
                    &mut reader_bytes(&raw, file_type),
                    30,
                )
                .unwrap();
                assert_eq!(got.boundaries_3d().len(), 1);
                assert_eq!(got.boundaries_uv().len(), 1);
                assert!(matches!(got.boundaries_3d()[0].kind(), CurveKind::Line(_)));
                assert!(matches!(
                    got.boundaries_uv()[0].kind(),
                    CurveKind::BSpline(_)
                ));
                assert_eq!(got.boundaries_uv()[0].type_code(), BSPLINE_CURVE_TYPE);
                assert_eq!(got.boundaries_uv()[0].dim(), 2);
                assert_curves_match_points(&k_opt, &got.boundaries_3d()[0], &line_3d);
                assert_curves_match_points(&k_opt, &got.boundaries_uv()[0], &bspline_2d);
                assert!(
                    (got.boundaries_uv()[0].evaluate_point(&k_opt, 0.5).unwrap()
                        - Point3::new(0.5, 0.5, 0.0))
                    .length()
                        < 1.0e-12
                );
                assert_eq!(got.implicit_outer(), implicit_outer);

                let mut poly_db = reader_bytes(&poly, file_type);
                let ty = poly_db.read_type(false).unwrap().type_code.unwrap();
                let got_poly = Surface::read_from_db(&k_opt, ty, &mut poly_db, 30).unwrap();
                let SurfaceKind::CurveBounded(inner) = got_poly.kind() else {
                    panic!("expected CurveBounded");
                };
                assert!(matches!(
                    inner.boundaries_uv()[0].kind(),
                    CurveKind::BSpline(_)
                ));
                assert_eq!(inner.implicit_outer(), implicit_outer);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
