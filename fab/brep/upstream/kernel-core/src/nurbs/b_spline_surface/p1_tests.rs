
    use super::*;
    use crate::curve::curve::Curve;
    use crate::error::nurbs::NurbsFailure;
    use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData};
    use crate::surface::plane::Plane;
    use crate::surface::surf_of_extrusion::SurfOfExtrusion;
    use crate::surface::surface::Surface as SmSurface;

    fn bilinear() -> BSplineSurface {
        BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
        )
        .unwrap()
    }

    #[test]
    fn evaluation_content_tracks_edits_to_a_shared_or_unique_nurb() {
        use crate::geom::content::Digest;

        let evaluation_id = |s: &BSplineSurface| {
            let mut d = Digest::new();
            s.write_evaluation_content(&mut d).unwrap();
            d.finish()
        };
        let original = bilinear();
        let mut edited = original.copy();
        let before = evaluation_id(&original);
        assert_eq!(evaluation_id(&edited), before);
        assert!(edited.nurb.is_cell(&original.nurb.cell()));

        edited.nurb.as_mut().unwrap().swap_uv();
        assert_eq!(evaluation_id(&original), before);
        assert_ne!(evaluation_id(&edited), before);

        edited.nurb.as_mut().unwrap().swap_uv();
        assert_eq!(evaluation_id(&edited), before);
    }

    /// A point 10 off the plane has no foot within the tolerance: the inversion names
    /// the tolerance it searched within, class not within tolerance, status `SM_ERR`.
    #[test]
    fn step_inversion_of_a_point_off_the_surface_names_its_tolerance() {
        let k = Kernel::default();
        let s = bilinear();
        let dom = s.natural_uv_domain();
        let e = s
            .step_inversion(&k, &dom, Point3::new(5.0, 5.0, 10.0), 1e-6, None)
            .unwrap_err();
        assert_eq!(
            e.nurbs_failure(),
            Some(&NurbsFailure::BSpline(
                BSplineFailure::NoFootWithinTolerance { tolerance: 1e-6 }
            )),
            "{e:?}"
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::NotWithinTolerance);
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert!(!e.is_defect() && !e.is_refusal(), "{e:?}");
    }

    /// A copy of a NURB stored compactly with knots already fixed up is that NURB value for
    /// value, so it shares the cell and the control-net index built on it: the copy's point
    /// solves don't build the index again. An edit of the copy detaches it and drops the index.
    #[test]
    fn a_copy_of_a_fixed_up_nurb_shares_its_cell_and_index() {
        let s = bilinear();
        let built = s.nurb.cell_index(|| Ok(None)).map(|i| i.is_none()).unwrap();
        assert!(
            built,
            "the first read builds (here: no index for a 2 x 2 net)"
        );
        let copy = s.copy();
        assert!(
            copy.nurb.is_cell(&s.nurb.cell()),
            "an as-is copy shares the cell"
        );
        assert!(copy.approx_eq(&s));
        let mut rebuilt = false;
        let _ = copy.nurb.cell_index(|| {
            rebuilt = true;
            Ok(None)
        });
        assert!(!rebuilt, "the copy reads the index built on the original");
        let mut edited = s.copy();
        edited.nurb.detach();
        assert!(
            !edited.nurb.is_cell(&s.nurb.cell()),
            "an edit detaches the copy"
        );
        let _ = edited.nurb.cell_index(|| {
            rebuilt = true;
            Ok(None)
        });
        assert!(rebuilt, "a detached copy builds its own index");
    }

    #[test]
    fn bilinear_counts_and_domain() {
        let s = bilinear();
        assert_eq!(s.degree(SurfParamType::U), 1);
        assert_eq!(s.degree(SurfParamType::V), 1);
        assert_eq!(s.number_control_points(SurfParamType::U), 2);
        assert_eq!(s.number_control_points(SurfParamType::Both), 4);
        assert_eq!(s.number_natural_knots(SurfParamType::V), 4);
        assert!(!s.is_rational());
        let d = s.natural_uv_domain();
        assert_eq!(
            (d.u_min(), d.v_min(), d.u_max(), d.v_max()),
            (0.0, 0.0, 1.0, 1.0)
        );
        let net = s.control_point_net().unwrap();
        assert_eq!(net.points.len(), 4);
        assert!(net.weights.is_empty());
        assert_eq!(net.points[1], Point3::new(0.0, 10.0, 0.0));
    }

    #[test]
    fn empty_surface_queries() {
        let mut s = BSplineSurface::new();
        assert_eq!(s.degree(SurfParamType::U), 0);
        assert_eq!(s.number_control_points(SurfParamType::Both), 0);
        assert!(!s.is_rational());
        assert!(s.make_nurb().is_err());
        assert!(s.knots(SurfParamType::U, None).is_err());
        assert!(matches!(
            s.canonical(),
            Err(e) if e.sm_status() == Some(1006)
                && e.nurbs_failure()
                    == Some(&NurbsFailure::BSpline(BSplineFailure::NoNurbsForm))
        ));
        assert!(s.copy().gw_nurb().is_none());
        assert!(s.approx_eq(&BSplineSurface::new()));
    }

    /// Two distinct cubic breakpoints must not be snapped into a sixfold knot.
    /// Greville control coordinates reproduce the plane (u, v, 0) exactly by
    /// linear precision, regardless of the widths of its parameter spans.
    #[test]
    fn canonical_preserves_refined_chamfer_knots() {
        let knots = [
            0.0,
            0.9999999674885643,
            0.9999999751022175,
            0.9999999812582779,
            0.9999999874143383,
            0.9999999995343383,
        ];
        let mult = [4, 3, 3, 3, 3, 4];
        let full: Vec<f64> = knots
            .iter()
            .zip(mult)
            .flat_map(|(&u, m)| std::iter::repeat_n(u, m))
            .collect();
        let mut points = Vec::new();
        for i in 0..full.len() - 4 {
            let u = (full[i + 1] + full[i + 2] + full[i + 3]) / 3.0;
            points.push(Point3::new(u, 0.0, 0.0));
            points.push(Point3::new(u, 1.0, 0.0));
        }
        let surface = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 3,
            v_degree: 1,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &mult,
            v_multiplicities: &[2, 2],
            u_knots: &knots,
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        let net = surface.gw_nurb().unwrap();
        assert_eq!(net.u_knots(), full.as_slice());
        let pieces = crate::nurbs::srf_tool::p1::decompose_to_bez(net).unwrap();
        assert!(!pieces.is_empty());
        let canonical = surface.canonical().unwrap();
        assert_eq!(canonical.u_multiplicities, mult.to_vec());
        assert_eq!(canonical.control_points, points);
        // A copy is the same surface: the offset, mirror and inversion all work on one.
        let copied = surface.copy().canonical().unwrap();
        assert_eq!(copied.u_knots, canonical.u_knots);
        assert_eq!(copied.u_multiplicities, canonical.u_multiplicities);
        assert_eq!(copied.control_points, canonical.control_points);
    }

    #[test]
    fn canonical_round_trip() {
        let pts: Vec<Point3> = (0..6)
            .map(|k| Point3::new(f64::from(k / 3), f64::from(k % 3), f64::from(k)))
            .collect();
        let data = CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 2,
            control_points: &pts,
            form: BSplineSurfaceForm::QuadricSurf,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 2.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: Some(&[1.0, 2.0, 1.0, 1.0, 2.0, 1.0]),
            uv_domain: None,
        };
        let s = BSplineSurface::create_canonical(&data).unwrap();
        assert!(s.is_rational());
        let c = s.canonical().unwrap();
        assert_eq!(c.u_degree, 1);
        assert_eq!(c.v_degree, 2);
        assert_eq!(c.form, BSplineSurfaceForm::QuadricSurf);
        assert_eq!(c.u_multiplicities, vec![2, 2]);
        assert_eq!(c.weights.len(), 6);
        for (a, b) in c.control_points.iter().zip(&pts) {
            assert!((*a - *b).length() < 1e-12);
        }
        let mut bad = data;
        bad.u_degree = 0;
        assert!(matches!(
            BSplineSurface::create_canonical(&bad),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// NaN weights are refused, not replaced by 1.0 (#35667). The all-ones test
    /// `(w - 1).abs() > EFF_ZERO` is false for NaN, so weights of 1.0 and NaN used to
    /// build a non-rational surface as if every weight were 1.0. The refusal is the
    /// NLib routine's failure with the weight check as its cause.
    #[test]
    fn canonical_refuses_nan_weights() {
        let pts: Vec<Point3> = (0..4)
            .map(|k| Point3::new(f64::from(k / 2), f64::from(k % 2), 0.0))
            .collect();
        let data = |weights: &'static [f64]| CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(weights),
            uv_domain: None,
        };
        let ones = BSplineSurface::create_canonical(&data(&[1.0; 4])).unwrap();
        assert!(!ones.is_rational());
        for weights in [&[1.0, f64::NAN, 1.0, 1.0][..], &[f64::NAN; 4][..]] {
            let e = BSplineSurface::create_canonical(&data(weights)).unwrap_err();
            assert_eq!(
                e.nurbs_failure(),
                Some(&NurbsFailure::BSpline(BSplineFailure::RoutineFailed)),
                "{weights:?}: {e:?}"
            );
            assert_eq!(e.operation(), OP_CANON, "{e:?}");
            assert_eq!(
                e.cause().and_then(SolidError::nurbs_failure),
                Some(&NurbsFailure::Weight),
                "{weights:?}: {e:?}"
            );
        }
    }

    #[test]
    fn greville_and_knots() {
        let s = bilinear();
        assert_eq!(s.greville_abscissa(SurfParamType::U, 0).unwrap(), 0.0);
        assert_eq!(s.greville_abscissa(SurfParamType::U, 5).unwrap(), 1.0);
        let (k, m) = s.knots(SurfParamType::V, None).unwrap();
        assert_eq!(k, vec![0.0, 1.0]);
        assert_eq!(m, vec![2, 2]);
    }

    #[test]
    fn transform_moves_net() {
        let mut s = bilinear();
        let mut f = Axis2Placement::default();
        f.set_canonical(
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        s.transform(&f, Some(Vec3::new(2.0, 2.0, 2.0))).unwrap();
        let net = s.control_point_net().unwrap();
        assert_eq!(net.points[3], Point3::new(21.0, 22.0, 3.0));
    }

    #[test]
    fn cone_patch_forms() {
        let f = Axis2Placement::default();
        let cyl = BSplineSurface::create_cone_patch(
            &f,
            1.0,
            1.0,
            0.0,
            360.0,
            1.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        assert_eq!(cyl.form(), BSplineSurfaceForm::CylindricalSurf);
        assert!(cyl.is_rational());
        let cone = BSplineSurface::create_cone_patch(
            &f,
            2.0,
            1.0,
            0.0,
            90.0,
            1.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        assert_eq!(cone.form(), BSplineSurfaceForm::ConicalSurf);
        assert!(BSplineSurface::create_cone_patch(
            &f,
            -1.0,
            1.0,
            0.0,
            90.0,
            1.0,
            NurbCircleParam::Quadratic
        )
        .is_err());
    }

    #[test]
    fn back_edges_are_unported() {
        let k = &Kernel::default();
        let s = bilinear();
        assert!(s.is_kind_of(BSplineSurface::TYPE).unwrap());
        assert!(!s.is_kind_of(PLANE_TYPE).unwrap());
        let req = BoundingBoxRequest {
            normal: true,
            ..BoundingBoxRequest::default()
        };
        assert!(s
            .calculate_bounding_box(k, &s.natural_uv_domain(), &req)
            .is_ok());
        // the polar box uses SmSurface::EvaluateNormal (surface::surface::p7)
        let req = BoundingBoxRequest {
            polar: true,
            ..BoundingBoxRequest::default()
        };
        assert!(s
            .calculate_bounding_box(k, &s.natural_uv_domain(), &req)
            .is_ok());
        // a vector with no direction: no surface is parallel to it (WR-39)
        assert!(!s.is_parallel_to_vector(Vec3::new(0.0, 0.0, 0.0)).unwrap());
    }

    #[test]
    fn read_rejects_oversized_header() {
        // A header declaring ~1e18 control points must fail cleanly, not abort on
        // allocation or overflow `n + p + 1`.
        for text in [
            "1000000000 1000000000\n3 3\n0\n0 0 0\n",
            "9223372036854775807 0\n3 3\n0\n",
        ] {
            let mut db = DatabaseReader::new();
            db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
            assert!(BSplineSurface::read_from_db(&mut db, 30).is_err());
        }
        let mut bin = Vec::new();
        for v in [i64::MAX / 2, 1] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let mut db = DatabaseReader::new();
        db.open_for_read(bin, FileType::Binary);
        assert!(BSplineSurface::read_from_db(&mut db, 30).is_err());
    }

    #[test]
    fn read_ascii_db() {
        let text = "1 1\n1 1\n0\n0 0 0\n0 1 0\n1 0 0\n1 1 1\n0\n0\n1\n1\n0\n0\n1\n1\n";
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let s = BSplineSurface::read_from_db(&mut db, 30).unwrap();
        assert_eq!(s.number_control_points(SurfParamType::Both), 4);
        let (_, _, cps) = s.control_points().unwrap();
        assert_eq!(cps[3].z, 1.0);
        assert_eq!(cps[3].w, NOW);
    }

    #[test]
    fn canonical_huge_multiplicities_do_not_allocate() {
        // fuzz regressions (nurbs.b_spline_surface_p1 fuzz00115, fuzz00156): huge
        // multiplicities aborted (or overflowed) the knot expansion
        let pts: Vec<Point3> = (0..6)
            .map(|k| Point3::new(f64::from(k / 3), f64::from(k % 3), f64::from(k)))
            .collect();
        let data = |u: &'static [usize], v: &'static [usize]| CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 2,
            control_points: &[],
            form: BSplineSurfaceForm::QuadricSurf,
            u_multiplicities: u,
            v_multiplicities: v,
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 2.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            uv_domain: None,
        };
        for (u, v) in [
            (&[2, 1 << 31][..], &[3, 3][..]),
            (&[2, 2][..], &[3, usize::MAX][..]),
            (&[usize::MAX, 2][..], &[3, 3][..]),
            // wrapped point count 2^63 * 2 == 0 with no points: still no allocation
            (&[2, 1 << 63][..], &[3, 2][..]),
        ] {
            let mut d = data(u, v);
            d.control_points = &pts;
            assert!(BSplineSurface::create_canonical(&d).is_err());
            d.control_points = &[];
            assert!(BSplineSurface::create_canonical(&d).is_err());
        }
    }

    fn quadratic_patch(pts: &[Point3; 9]) -> BSplineSurface {
        BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 2,
            v_degree: 2,
            control_points: pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[3, 3],
            v_multiplicities: &[3, 3],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            uv_domain: None,
        })
        .unwrap()
    }

    fn parallel(s: &BSplineSurface, v: Vec3) -> bool {
        s.is_parallel_to_vector(v).unwrap()
    }

    fn srf_parallel(s: &SmSurface, k: &Kernel, v: Vec3) -> bool {
        s.is_parallel_to_vector(k, v).unwrap()
    }

    /// WR-39: a vector that cannot be unitised has no direction, so no surface is
    /// parallel to it (upstream returned the failed `Unitize` status, read as `TRUE`).
    #[test]
    fn wr39_zero_vector_is_never_parallel() {
        let srf = bilinear();
        let empty = BSplineSurface::new();
        let axis = Axis2Placement::default();
        let plane = Plane::create_canonical(&axis).unwrap();
        let tiny = Vec3::new(1.0e-15, 0.0, 0.0);

        for v in [Vec3::ZERO, tiny] {
            assert!(!parallel(&srf, v));
            assert!(!parallel(&empty, v));
            assert!(!plane.is_parallel_to_vector(v));
        }

        assert!(plane.is_parallel_to_vector(Vec3::X));
        assert!(!plane.is_parallel_to_vector(Vec3::Z));
        assert!(!parallel(&empty, Vec3::X));
    }

    /// WR-39: the rows' points are tested against the chord direction, so rulings
    /// parallel to the vector away from the origin are found (upstream passed the second
    /// point as the line's direction and missed each of these).
    #[test]
    fn wr39_translated_quadratic_extruded_surfaces_u_and_v_directions() {
        // Constant-U rulings parallel to +Z, translated near (10, 20, 5).
        let u_extruded = quadratic_patch(&[
            Point3::new(10.0, 20.0, 5.0),
            Point3::new(10.0, 20.0, 7.0),
            Point3::new(10.0, 20.0, 9.0),
            Point3::new(11.0, 21.0, 5.0),
            Point3::new(11.0, 21.0, 7.0),
            Point3::new(11.0, 21.0, 9.0),
            Point3::new(12.0, 20.0, 5.0),
            Point3::new(12.0, 20.0, 7.0),
            Point3::new(12.0, 20.0, 9.0),
        ]);
        assert!(parallel(&u_extruded, Vec3::Z));
        assert!(parallel(&u_extruded, Vec3::new(0.0, 0.0, -3.0)));
        assert!(!parallel(&u_extruded, Vec3::X));

        // Constant-V rulings parallel to +X, translated near (10, 20, 5).
        let v_extruded = quadratic_patch(&[
            Point3::new(10.0, 20.0, 5.0),
            Point3::new(10.0, 21.0, 6.0),
            Point3::new(10.0, 22.0, 5.0),
            Point3::new(13.0, 20.0, 5.0),
            Point3::new(13.0, 21.0, 6.0),
            Point3::new(13.0, 22.0, 5.0),
            Point3::new(16.0, 20.0, 5.0),
            Point3::new(16.0, 21.0, 6.0),
            Point3::new(16.0, 22.0, 5.0),
        ]);
        assert!(parallel(&v_extruded, Vec3::X));
        assert!(!parallel(&v_extruded, Vec3::Y));

        // Ruling whose second control point lands at (0, 0, 0) while non-degenerate.
        let through_origin = quadratic_patch(&[
            Point3::new(0.0, 0.0, -1.0),
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 1.0),
            Point3::new(1.0, 0.0, -1.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 1.0),
            Point3::new(2.0, 1.0, -1.0),
            Point3::new(2.0, 1.0, 0.0),
            Point3::new(2.0, 1.0, 1.0),
        ]);
        assert!(parallel(&through_origin, Vec3::Z));
    }

    /// WR-39: points off the ruling's line are caught (upstream measured them against
    /// the wrong line and called both surfaces parallel).
    #[test]
    fn wr39_bent_non_parallel_surface_false_positive_rejected() {
        // Each i_u row has P[i_u][1] - P[i_u][0] = (0, 0, 2) parallel to +Z, while
        // P[i_u][2] = P[i_u][0] + 0.5 * P[i_u][1] bends >11 units off the +Z line yet
        // lies on the wrong line P[i_u][0] + t * P[i_u][1].
        let bent_u = quadratic_patch(&[
            Point3::new(10.0, 20.0, 5.0),
            Point3::new(10.0, 20.0, 7.0),
            Point3::new(15.0, 30.0, 8.5),
            Point3::new(11.0, 20.0, 5.0),
            Point3::new(11.0, 20.0, 7.0),
            Point3::new(16.5, 30.0, 8.5),
            Point3::new(12.0, 20.0, 5.0),
            Point3::new(12.0, 20.0, 7.0),
            Point3::new(18.0, 30.0, 8.5),
        ]);
        assert!(!parallel(&bent_u, Vec3::Z));

        // Same false-positive pattern in the V-constant loop along +X.
        let bent_v = quadratic_patch(&[
            Point3::new(10.0, 20.0, 5.0),
            Point3::new(10.0, 21.0, 5.0),
            Point3::new(10.0, 22.0, 6.0),
            Point3::new(12.0, 20.0, 5.0),
            Point3::new(12.0, 21.0, 5.0),
            Point3::new(12.0, 22.0, 6.0),
            Point3::new(16.0, 30.0, 7.5),
            Point3::new(16.0, 31.5, 7.5),
            Point3::new(16.0, 33.0, 9.0),
        ]);
        assert!(!parallel(&bent_v, Vec3::X));
    }

    /// WR-39 through [`SmSurface::is_parallel_to_vector`]'s dispatch: a plane, a B-spline
    /// and a surface of extrusion.
    #[test]
    fn wr39_surface_dispatch() {
        let k = Kernel::default();

        let axis = Axis2Placement::default();
        let plane = Plane::create_canonical(&axis).unwrap();
        let s_plane = SmSurface::from(plane);
        assert!(!srf_parallel(&s_plane, &k, Vec3::ZERO));
        assert!(srf_parallel(&s_plane, &k, Vec3::Y));
        assert!(!srf_parallel(&s_plane, &k, Vec3::Z));

        let patch = quadratic_patch(&[
            Point3::new(10.0, 20.0, 5.0),
            Point3::new(10.0, 20.0, 7.0),
            Point3::new(10.0, 20.0, 9.0),
            Point3::new(11.0, 21.0, 5.0),
            Point3::new(11.0, 21.0, 7.0),
            Point3::new(11.0, 21.0, 9.0),
            Point3::new(12.0, 20.0, 5.0),
            Point3::new(12.0, 20.0, 7.0),
            Point3::new(12.0, 20.0, 9.0),
        ]);
        let s_bspline = SmSurface::from(patch);
        assert!(!srf_parallel(&s_bspline, &k, Vec3::ZERO));
        assert!(srf_parallel(&s_bspline, &k, Vec3::Z));

        let gen_pts = [
            Point3::new(10.0, 20.0, 5.0),
            Point3::new(12.0, 20.0, 5.0),
            Point3::new(14.0, 20.0, 5.0),
        ];
        let gen_bs = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &gen_pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            trim: None,
        })
        .unwrap();
        let ext = SurfOfExtrusion::new(
            &k,
            Curve::from(gen_bs),
            Point3::new(10.0, 20.0, 5.0),
            Vec3::Z,
            Extent2d::from_bounds(0.0, 0.0, 1.0, 2.0),
            false,
        )
        .unwrap();
        let s_ext = SmSurface::from(ext);
        assert!(!srf_parallel(&s_ext, &k, Vec3::ZERO));
        assert!(srf_parallel(&s_ext, &k, Vec3::Z));
        assert!(srf_parallel(&s_ext, &k, Vec3::X));
        assert!(!srf_parallel(&s_ext, &k, Vec3::Y));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
