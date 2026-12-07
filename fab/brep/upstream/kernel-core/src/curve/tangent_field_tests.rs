
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;

    fn hermite(p1: [f64; 3], d1: [f64; 3], p2: [f64; 3], d2: [f64; 3], dim: u64) -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::from_array(p1),
            Vec3::from_array(d1),
            Vec3::from_array(p2),
            Vec3::from_array(d2),
            dim,
        ))
    }

    fn domain() -> Extent2d {
        let mut d = Extent2d::new();
        d.set_min_max(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0))
            .unwrap();
        d
    }

    #[test]
    fn type_queries() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(CRV_ON_SURF_TYPE));
        assert!(is_kind_of(curve_base::TYPE));
        assert!(!is_kind_of(curve_base::BSPLINE_CURVE_TYPE));
        assert_eq!(TYPE_STRING, "SmTangentField_TYPE");
        assert_eq!(CLASS_STRING, "SmTangentField");
        assert_eq!(TangentDirType::Interpolate.code(), 1);
    }

    fn unit_square() -> crate::nurbs::b_spline_surface::BSplineSurface {
        crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        )
        .unwrap()
    }

    #[test]
    fn ends_return_stored_tangents() {
        let k = &Kernel::default();
        let uv = hermite(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            2,
        );
        let srf = unit_square();
        let s = Vec3::new(0.0, 1.0, 0.0);
        let e = Vec3::new(0.0, 0.0, 1.0);
        let tf = TangentField::new(
            k,
            &uv,
            &srf,
            TangentDirType::Interpolate,
            s,
            e,
            Some(domain()),
        )
        .unwrap();
        assert_eq!(tf.evaluate_point(k, 0.0).unwrap(), s);
        assert_eq!(tf.evaluate_point(k, 1.0).unwrap(), e);
        let d = tf.evaluate(k, 1.0, 1).unwrap();
        assert_eq!(d[1], Vec3::new(0.0, 0.0, 0.0));
        let err = tf.evaluate(k, 0.0, 2).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::TooManyDerivatives { asked: 2, most: 1 })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        // inside the interval: the surface normal (surface::surface::p7) is available
        assert!(tf.evaluate_point(k, 0.5).is_ok());
        // without a domain: the surface's natural UV domain
        let n = TangentField::new(k, &uv, &srf, TangentDirType::Interpolate, s, e, None).unwrap();
        assert_eq!(n.evaluate_point(k, 0.0).unwrap(), s);
    }

    #[test]
    fn equality_same_surface() {
        let k = &Kernel::default();
        let uv = hermite(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            2,
        );
        let srf = unit_square();
        let s = Vec3::new(0.0, 1.0, 0.0);
        let e = Vec3::new(0.0, 0.0, 1.0);
        let a = TangentField::new(
            k,
            &uv,
            &srf,
            TangentDirType::Interpolate,
            s,
            e,
            Some(domain()),
        )
        .unwrap();
        let b = TangentField::new(k, &uv, &srf, TangentDirType::Constant, s, e, Some(domain()))
            .unwrap();
        assert!(a.approx_eq(k, &a).unwrap());
        assert!(!a.approx_eq(k, &b).unwrap());
        let srf2 = unit_square();
        let c = TangentField::new(
            k,
            &uv,
            &srf2,
            TangentDirType::Interpolate,
            s,
            e,
            Some(domain()),
        )
        .unwrap();
        // equal surfaces through SmSurface::operator==
        assert!(a.approx_eq(k, &c).unwrap());
    }

    #[test]
    fn create_checks_ends() {
        let k = &Kernel::default();
        let base = hermite(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            3,
        );
        let uv = hermite(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            2,
        );
        let sc = hermite(
            [0.0; 3],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            3,
        );
        let ec = hermite(
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            3,
        );
        let srf = unit_square();
        let start = CurveEnd {
            curve: &sc,
            param: 0.0,
            opposite: false,
        };
        let end = CurveEnd {
            curve: &ec,
            param: 0.0,
            opposite: true,
        };
        // matching ends build the field over the surface's natural UV domain
        assert!(TangentField::create(k, 1e-6, &base, &uv, &srf, start, end).is_ok());
        // a mismatched end is SM_ERR
        let bad = CurveEnd {
            curve: &ec,
            param: 1.0,
            opposite: false,
        };
        assert!(matches!(
            TangentField::create(k, 1e-6, &base, &uv, &srf, start, bad),
            Err(e) if crate::error::upstream_status(&e) == Some(1001)
                && matches!(e.curve_failure(), Some(CurveFailure::EndsApart { gap, tolerance })
                    if *gap > 1e-6 && *tolerance == 1e-6)
        ));
        // and so is a mismatched start
        let bad_start = CurveEnd {
            curve: &sc,
            param: 1.0,
            opposite: false,
        };
        assert!(matches!(
            TangentField::create(k, 1e-6, &base, &uv, &srf, bad_start, end),
            Err(e) if crate::error::upstream_status(&e) == Some(1001)
                && matches!(e.curve_failure(), Some(CurveFailure::StartsApart { gap, tolerance })
                    if *gap > 1e-6 && *tolerance == 1e-6)
        ));
    }

    #[test]
    fn curve_kind_round_trips_through_the_database() {
        use crate::topology::database_io::DatabaseWriter;
        use crate::topology::geometry_write::write_curve;
        let k = &Kernel::default();
        let uv = Curve::from(
            crate::nurbs::b_spline_curve::BSplineCurve::create_line_segment(
                2,
                Vec3::new(0.1, 0.2, 0.0),
                Vec3::new(0.8, 0.9, 0.0),
            )
            .unwrap(),
        );
        let tf = TangentFieldCurve::new(
            k,
            uv,
            Surface::from(unit_square()),
            TangentDirType::Interpolate,
            Vec3::new(0.0, 1.0, 0.5),
            Vec3::new(1.0, 0.0, -0.5),
            None,
        )
        .unwrap();
        let c = Curve::from(tf);
        assert_eq!(c.type_code(), TYPE);
        assert_eq!(c.type_string(), TYPE_STRING);
        for ft in [FileType::Binary, FileType::Ascii] {
            let mut w = DatabaseWriter::open_for_write(ft);
            w.write_type(c.type_code(), Some(c.dim()));
            write_curve(&c, &mut w, 30).unwrap();
            let mut db = DatabaseReader::new();
            db.open_for_read(w.into_bytes(), ft);
            let h = db.read_type(true).unwrap();
            let r =
                Curve::read_from_db(k, h.type_code.unwrap(), &mut db, h.dim.unwrap(), 30).unwrap();
            assert_eq!(r.type_code(), TYPE);
            assert!(r.approx_eq(k, &c).unwrap());
            for t in [0.0, 0.3, 0.5, 1.0] {
                assert_eq!(
                    r.evaluate_point(k, t).unwrap(),
                    c.evaluate_point(k, t).unwrap()
                );
            }
            assert!(r.evaluate(k, 0.5, 2, true, true).is_err());
            // the base Copy slices the derived object
            assert_eq!(r.copy(k).unwrap().type_code(), CRV_ON_SURF_TYPE);
        }
    }

    #[test]
    fn read_binary_members_then_base() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1_u64.to_ne_bytes());
        for x in [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0] {
            bytes.extend_from_slice(&x.to_ne_bytes());
        }
        // the SmCrvOnSurf part runs out of data: its status is ignored
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes.clone(), FileType::Binary);
        let rec = read_from_db(&Kernel::default(), &mut db, 3, 30).unwrap();
        assert_eq!(rec.dir_type, 1);
        assert_eq!(rec.end_tangent, Vec3::new(4.0, 5.0, 6.0));
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes.get(..20).unwrap().to_vec(), FileType::Binary);
        assert!(matches!(
            read_from_db(&Kernel::default(), &mut db, 3, 30),
            Err(SolidError::InvalidInput { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
