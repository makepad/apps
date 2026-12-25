
    use super::*;
    use crate::error::nurbs::NurbsFailure;
    use crate::math::det;
    use crate::Kernel;

    fn cubic() -> BSplineCurve {
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.0, NOW),
            CPoint::new(3.0, 2.0, 1.0, NOW),
            CPoint::new(4.0, 0.0, 0.0, NOW),
            CPoint::new(5.0, -1.0, 2.0, NOW),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        BSplineCurve::from_nurb(Curve::new(pw, 3, u).unwrap(), 3, false)
    }

    #[test]
    fn unclamped_curve_evaluates_both_inner_domain_ends() {
        let knots = vec![0.0, 0.1, 0.2, 0.5, 0.8, 0.9, 1.0];
        let controls = [(0.1, 0.2), (0.5, 0.9), (0.9, 0.3), (0.6, 0.1)];
        // At U[2] the nonzero basis weights are 3/4 and 1/4 on P0,P1.
        // At U[4] they are 1/4 and 3/4 on P2,P3. For a rational curve
        // multiply these by the control weights, then divide by their sum.
        for (weights, expected) in [
            (
                None,
                [Vec3::new(0.2, 0.375, 0.0), Vec3::new(0.675, 0.15, 0.0)],
            ),
            (
                Some([2.0, 1.0, 3.0, 1.0]),
                [Vec3::new(11.0 / 70.0, 0.3, 0.0), Vec3::new(0.75, 0.2, 0.0)],
            ),
        ] {
            let pw = controls
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| match weights {
                    Some(w) => CPoint::new(x * w[i], y * w[i], NOZ, w[i]),
                    None => CPoint::new(x, y, NOZ, NOW),
                })
                .collect();
            let curve = BSplineCurve::from_nurb(Curve::new(pw, 2, knots.clone()).unwrap(), 2, true);
            for (t, expected) in [0.2, 0.8].into_iter().zip(expected) {
                let point = curve.evaluate_point(t).unwrap();
                assert!((point - expected).length() < 1e-12, "{t}: {point:?}");
                assert!((point - curve.evaluate(t, 1, true, false).unwrap()[0]).length() < 1e-12);
            }
            assert!(curve.evaluate_point(0.5).is_ok());
        }
    }

    #[test]
    fn evaluate_into_matches_evaluate_bit_for_bit() {
        let bits = |v: &[Vec3]| -> Vec<[u64; 3]> {
            v.iter()
                .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()])
                .collect()
        };
        // the second curve has a zero first derivative at t = 0 (repeated point)
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(3.0, 2.0, 1.0, NOW),
            CPoint::new(4.0, 0.0, 0.0, NOW),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let cusp = BSplineCurve::from_nurb(Curve::new(pw, 3, u).unwrap(), 3, false);
        for c in [cubic(), cusp] {
            for t in [-0.25, 0.0, 0.3, 0.5, 0.75, 1.0, 1.5] {
                for from_left in [true, false] {
                    for nzt in [true, false] {
                        for nd in 0..MAX_DERIV + 2 {
                            let full = c.evaluate(t, nd, from_left, nzt);
                            let mut out = vec![Vec3::new(7.0, 7.0, 7.0); nd + 1];
                            let r = c.evaluate_into(t, from_left, nzt, &mut out);
                            match full {
                                Ok(full) => {
                                    assert!(r.is_ok());
                                    assert_eq!(bits(&full), bits(&out));
                                }
                                Err(e) => assert_eq!(r.err(), Some(e)),
                            }
                        }
                    }
                }
            }
        }
        assert_cause(
            &cubic()
                .evaluate_into(0.5, true, false, &mut [])
                .unwrap_err(),
            BSplineFailure::NoOutputSlot,
        );
    }

    #[test]
    fn empty_curve_has_no_nurb() {
        let mut c = BSplineCurve::new(2);
        assert!(c.gw_nurb().is_none());
        assert_eq!(c.natural_interval(), Extent1d::from_min_max(0.0, 0.0));
        let e = c.make_nurb().unwrap_err();
        assert_cause(&e, BSplineFailure::NoNurbsForm);
        assert_eq!(c.evaluate_point(0.5).unwrap_err(), e);
        // the methods that made their own status of it now pass it on
        let ivl = Extent1d::from_min_max(1.0, 2.0);
        assert_eq!(c.edit_parameterization(&ivl).unwrap_err(), e);
        assert!(c.remove_extra_knots(1e-3).is_ok());
        assert_eq!(c.type_code(), 14033);
        assert_eq!(c.class_string(), "SmBSplineCurve");
        assert!(c.is_kind_of(BSplineCurve::TYPE).unwrap());
        assert!(!c.is_kind_of(1).unwrap());
        assert!(c.is_kind_of(14001).unwrap());
    }

    #[test]
    fn evaluate_ends_and_clamping() {
        let c = cubic();
        assert_eq!(c.evaluate_point(0.0).unwrap(), Point3::new(0.0, 0.0, 0.0));
        assert_eq!(c.evaluate_point(1.0).unwrap(), Point3::new(5.0, -1.0, 2.0));
        assert_eq!(c.evaluate_point(-3.0).unwrap(), Point3::new(0.0, 0.0, 0.0));
        let pv = c.evaluate(0.25, 2, true, true).unwrap();
        assert_eq!(pv.len(), 3);
        assert_eq!(pv[0], c.evaluate_point(0.25).unwrap());
        assert!(c.evaluate(0.25, 6, true, true).is_err());
    }

    #[test]
    fn zero_tangent_replaced() {
        // Two coincident start control points: zero first derivative at 0.
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
        ];
        let c = BSplineCurve::from_nurb(
            Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
            3,
            false,
        );
        let exact = c.evaluate(0.0, 1, false, false).unwrap();
        assert_eq!(exact[1], Vec3::ZERO);
        // The direction is the same however many derivatives are asked for (upstream gave
        // zero with one), and from either side: only the right one exists at the start.
        let fixed = c.evaluate(0.0, 2, false, true).unwrap();
        assert!(fixed[1].length() > 0.0);
        assert!(
            fixed[1].x > 0.0 && fixed[1].x == fixed[1].y,
            "{:?}",
            fixed[1]
        );
        for from_left in [false, true] {
            let one = c.evaluate(0.0, 1, from_left, true).unwrap();
            assert_eq!(one[1], fixed[1]);
        }
    }

    /// #33566: the cubic through (0,0) (1,1) (2,0) (2,0) (3,1) (4,0) with a double knot at
    /// `k` has a cusp there (the repeated point), a zero first derivative from both sides.
    /// With non-zero tangents asked it came back zero when one derivative was asked for, and
    /// with two its sign went by the half of the interval `k` is in. The curve arrives along
    /// (1, -1) and leaves along (1, 1), wherever the knot is and however many derivatives
    /// are asked for. The direction goes with the piece the derivatives are of: `from_left`
    /// is `Side::Left`, the span starting at the knot, so it is the leaving one.
    #[test]
    fn tangent_at_an_interior_cusp_is_the_way_the_curve_runs_on_each_side() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        for k in [0.25, 0.75] {
            let pw = [
                [0.0, 0.0],
                [1.0, 1.0],
                [2.0, 0.0],
                [2.0, 0.0],
                [3.0, 1.0],
                [4.0, 0.0],
            ]
            .map(|[x, y]| CPoint::new(x, y, 0.0, NOW))
            .to_vec();
            let u = vec![0.0, 0.0, 0.0, 0.0, k, k, 1.0, 1.0, 1.0, 1.0];
            let c = BSplineCurve::from_nurb(Curve::new(pw, 3, u).unwrap(), 3, false);
            for num_derivs in 1..=3 {
                for (from_left, want) in [(false, [h, -h]), (true, [h, h])] {
                    let exact = c.evaluate(k, num_derivs, from_left, false).unwrap();
                    assert_eq!(exact[1], Vec3::ZERO);
                    let got = c.evaluate(k, num_derivs, from_left, true).unwrap();
                    let dir = got[1] / got[1].length();
                    assert!(
                        (dir.x - want[0]).abs() < 1e-12
                            && (dir.y - want[1]).abs() < 1e-12
                            && dir.z == 0.0,
                        "k {k}, {num_derivs} derivatives, from_left {from_left}: {:?}",
                        got[1]
                    );
                    // the other derivatives are the exact ones
                    assert_eq!(got[0], exact[0]);
                    assert_eq!(got.get(2..), exact.get(2..));
                    // and the curve does run that way just off the point
                    let step = if from_left { 1e-3 } else { -1e-3 };
                    let near = c.evaluate(k + step, 1, from_left, false).unwrap()[1];
                    assert!(near.dot(got[1]) > 0.0, "{near:?} against {:?}", got[1]);
                }
            }
        }
    }

    #[test]
    fn copies_and_equality() {
        let c = cubic();
        let d = c.clone();
        assert!(c.approx_eq(&d));
        let mut e = c.copy();
        e.edit_end_point(Point3::new(9.0, 9.0, 9.0), true, None)
            .unwrap();
        assert!(!c.approx_eq(&e));
        assert_cause(
            &e.edit_end_point(Point3::ZERO, false, Some(2.0))
                .unwrap_err(),
            BSplineFailure::WeightOnNonRational,
        );
        let mut f = BSplineCurve::new(3);
        assert!(!c.approx_eq(&f));
        f.dim = 2;
        assert!(!BSplineCurve::new(3).approx_eq(&f));
    }

    /// A curve is a polynomial without weights or with weights that are all the same; a
    /// circle's quarter, whose middle weight is `cos 45°` of its end ones, is not. The curve
    /// with every weight 2 is the plain one, point for point: `(2 Σ N P) / (2 Σ N)`.
    #[test]
    fn a_curve_is_polynomial_without_weights_or_with_equal_ones() {
        assert!(cubic().is_polynomial().unwrap());
        let points = [(0.0, 0.0), (1.0, 2.0), (3.0, 2.0), (4.0, 0.0)];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let weighted = |w: [f64; 4]| {
            let pw = points
                .iter()
                .zip(w)
                .map(|(&(x, y), w)| CPoint::new(x * w, y * w, 0.0, w))
                .collect();
            BSplineCurve::from_nurb(Curve::new(pw, 3, knots.clone()).unwrap(), 3, false)
        };
        let doubled = weighted([2.0; 4]);
        assert!(doubled.is_rational().unwrap() && doubled.is_polynomial().unwrap());
        let plain = BSplineCurve::from_nurb(
            Curve::new(
                points
                    .iter()
                    .map(|&(x, y)| CPoint::new(x, y, 0.0, NOW))
                    .collect(),
                3,
                knots.clone(),
            )
            .unwrap(),
            3,
            false,
        );
        for t in [0.0, 0.25, 0.5, 1.0] {
            let (a, b) = (
                doubled.evaluate_point(t).unwrap(),
                plain.evaluate_point(t).unwrap(),
            );
            assert!((a - b).length() <= 1e-15, "{t}: {a:?} against {b:?}");
        }
        assert!(!weighted([1.0, 2.0, 2.0, 1.0]).is_polynomial().unwrap());
        let quarter = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::default(),
            1.0,
            0.0,
            90.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        assert!(!quarter.is_polynomial().unwrap());
    }

    #[test]
    fn queries() {
        let c = cubic();
        assert_eq!(c.degree().unwrap(), 3);
        assert_eq!(c.number_control_points().unwrap(), 5);
        assert_eq!(c.number_natural_knots().unwrap(), 9);
        assert!(!c.is_rational().unwrap());
        assert_eq!(c.greville_abscissa(0).unwrap(), 0.0);
        assert_eq!(c.greville_abscissa(4).unwrap(), 1.0);
        assert_eq!(c.greville_abscissa(1).unwrap(), (0.0 + 0.0 + 0.5) / 3.0);
        let (pts, w) = c.control_polygon().unwrap();
        assert_eq!(pts.len(), 5);
        assert!(w.is_empty());
        let (k, m) = c.knots(None).unwrap();
        assert_eq!(k, vec![0.0, 0.5, 1.0]);
        assert_eq!(m, vec![4, 1, 4]);
        let (min_c, conts) = c.calculate_continuities(&Kernel::default(), 1.0).unwrap();
        assert_eq!(conts.len(), 3);
        assert_eq!(conts[0], ContinuityType::Discontinuous);
        assert_eq!(conts[1], min_c);
        let t = c
            .tessellate(&Kernel::default(), &c.natural_interval(), 0.1, 10.0, 0)
            .unwrap();
        assert_eq!(t.parameters.first().copied(), Some(0.0));
        assert_eq!(t.parameters.last().copied(), Some(1.0));
    }

    #[test]
    fn factories() {
        let l =
            BSplineCurve::create_line_segment(2, Point3::ZERO, Point3::new(1.0, 1.0, 0.0)).unwrap();
        assert_eq!(l.form(), BSplineCurveForm::PolylineForm);
        assert_eq!(l.control_points().unwrap()[0].z, NOZ);
        assert!(BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::ZERO).is_err());
        let d = BSplineCurve::create_degenerate_curve(3, Point3::new(1.0, 2.0, 3.0)).unwrap();
        assert_eq!(d.evaluate_point(0.5).unwrap(), Point3::new(1.0, 2.0, 3.0));
        let c = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::default(),
            2.0,
            0.0,
            90.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let mid = c.evaluate_point(c.natural_interval().mid()).unwrap();
        assert!((mid.length() - 2.0).abs() < 1e-12);
        let a = BSplineCurve::create_arc_from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            NurbCircleParam::Quintic,
        )
        .unwrap();
        assert_eq!(a.degree().unwrap(), 5);
        assert!(BSplineCurve::create_arc_from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(-1.0, 0.0, 0.0),
            NurbCircleParam::Quadratic,
        )
        .is_err());
    }

    #[test]
    fn edits() {
        let mut c = cubic();
        c.edit_parameterization(&Extent1d::from_min_max(2.0, 4.0))
            .unwrap();
        assert_eq!(c.natural_interval(), Extent1d::from_min_max(2.0, 4.0));
        let mut m = c.create_mirror_curve(&Axis2Placement::default()).unwrap();
        let p = m.evaluate_point(4.0).unwrap();
        assert_eq!(p, Point3::new(5.0, -1.0, -2.0));
        m.transform(&Axis2Placement::default(), Some(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        assert_eq!(
            m.evaluate_point(4.0).unwrap(),
            Point3::new(10.0, -2.0, -4.0)
        );
        c.convert_to_2d().unwrap();
        assert_eq!(c.dim(), 2);
        c.convert_to_3d().unwrap();
        assert_eq!(c.control_points().unwrap()[4].z, 0.0);
        let pr = cubic()
            .create_plane_projection(ProjectionType::Parallel, Point3::ZERO, Vec3::Z, Vec3::Z)
            .unwrap();
        assert_eq!(pr.evaluate_point(1.0).unwrap(), Point3::new(5.0, -1.0, 0.0));
        assert!(cubic()
            .create_plane_projection(ProjectionType::Rotation, Point3::ZERO, Vec3::Z, Vec3::Z)
            .is_err());
        let mut s = BSplineCurve::new(3);
        assert_cause(
            &s.set_from_gw_nurb(None).unwrap_err(),
            BSplineFailure::NoNurbGiven,
        );
        s.set_from_gw_nurb(cubic().gw_nurb()).unwrap();
        assert_eq!(s.number_control_points().unwrap(), 5);
    }

    #[test]
    fn arc_from_points_names_unequal_radii() {
        let e = BSplineCurve::create_arc_from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 2.0, 0.0),
            NurbCircleParam::Quadratic,
        )
        .unwrap_err();
        assert!(
            matches!(
                e.nurbs_failure(),
                Some(&NurbsFailure::BSpline(BSplineFailure::ArcRadiiDiffer { radius, other, .. }))
                    if radius == 1.0 && other == 2.0
            ),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A sweep of a nanoradian is too small to make an arc of.
    #[test]
    fn arc_from_points_names_a_degenerate_sweep() {
        let t = 1e-9_f64;
        let e = BSplineCurve::create_arc_from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(det::cos(t), det::sin(t), 0.0),
            NurbCircleParam::Quadratic,
        )
        .unwrap_err();
        assert!(
            matches!(
                e.nurbs_failure(),
                Some(&NurbsFailure::BSpline(BSplineFailure::ArcSweepDegenerate { angle }))
                    if angle.abs() < 1e-6
            ),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::Degenerate);
    }

    #[test]
    fn fair_blend() {
        let pts = [Point3::ZERO, Point3::new(4.0, 0.0, 0.0)];
        let mut tans = [Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, -1.0, 0.0)];
        let mut hi = [Vec3::X, Vec3::Y];
        BSplineCurve::fair_blend_curve_derivatives(&pts, &mut tans, Some(&mut hi), true).unwrap();
        assert!(tans[0].length() > 0.0);
        let mut bad = [Vec3::X];
        assert_cause(
            &BSplineCurve::fair_blend_curve_derivatives(&pts, &mut bad, None, false).unwrap_err(),
            BSplineFailure::FairBlendInputs {
                points: 2,
                tangents: 1,
            },
        );
    }

    /// `e` is the B-spline failure `cause` with the status `SM_ERR` the bare status had, of
    /// the class the cause names.
    fn assert_cause(e: &SolidError, cause: BSplineFailure) {
        assert_eq!(
            e.nurbs_failure(),
            Some(&NurbsFailure::BSpline(cause)),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
        assert_eq!(e.kind(), cause.kind(), "{e:?}");
    }

    #[test]
    fn evaluate_point_keeps_the_evaluation_failure_as_its_cause() {
        // degree 3 over two control points, every knot 1e20: at t = NaN with
        // out-of-bounds evaluation on, `crv_eval` finds span 2 < p (UB-288)
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ];
        let nurb = Curve::new(pw, 3, vec![1e20; 6]).unwrap();
        let mut c = BSplineCurve::new(3);
        c.set_from_gw_nurb(Some(&nurb)).unwrap();
        c.set_out_of_bounds_enabled(true);
        let e = c.evaluate_point(f64::NAN).unwrap_err();
        assert_cause(&e, BSplineFailure::RoutineFailed);
        assert_eq!(e.operation(), OP_EVAL_PT);
        assert_eq!(
            e.cause().and_then(SolidError::nurbs_failure),
            Some(&NurbsFailure::BSpline(BSplineFailure::ControlPointsShort {
                span: 2,
                degree: 3,
                count: 2,
            }))
        );
    }

    #[test]
    fn bezier_split() {
        let a = CPoint::new(0.0, 0.0, NOZ, NOW);
        let b = CPoint::new(2.0, 2.0, NOZ, NOW);
        let c = CPoint::new(4.0, 0.0, NOZ, NOW);
        let q = split_quadratic_bezier(a, b, c);
        assert_eq!(q[2], CPoint::new(2.0, 1.0, NOZ, NOW));
        let d = CPoint::new(6.0, 2.0, NOZ, NOW);
        let k = split_cubic_bezier(a, b, c, d);
        assert_eq!(k[3], CPoint::new(3.0, 1.0, NOZ, NOW));
        assert_eq!(k[6], d);
    }

    fn canonical(mults: &[usize]) -> Result<BSplineCurve> {
        let pts = [Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 2.0, 0.0)];
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: mults,
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
    }

    #[test]
    fn canonical_huge_multiplicity_does_not_allocate() {
        // fuzz regression (nurbs.b_spline_curve_p1 fuzz00528): a 2^31 multiplicity
        // aborted the knot expansion; only the knots N_Iges126Crv reads are built now
        let plain = canonical(&[2, 2]).unwrap();
        let huge = canonical(&[2, 1 << 31]).unwrap();
        assert_eq!(plain.knots(None).unwrap(), huge.knots(None).unwrap());
        assert!(canonical(&[2, usize::MAX - 2]).is_ok());
        // total above usize::MAX, and a huge leading run (knots [0, 0, 0, 0] invalid)
        assert!(canonical(&[2, usize::MAX]).is_err());
        assert!(canonical(&[1 << 62, 2]).is_err());
        assert!(canonical(&[2]).is_err());
    }

    #[test]
    fn expanded_knots_lookup() {
        let e = ExpandedKnots::new(&[0.0, 0.5, 1.0], &[2, 1, 3], "test").unwrap();
        assert_eq!(e.len(), 6);
        assert_eq!(e.get(1), Some(0.0));
        assert_eq!(e.get(2), Some(0.5));
        assert_eq!(e.get(5), Some(1.0));
        assert_eq!(e.get(6), None);
        assert_eq!(e.prefix(4, "test").unwrap(), vec![0.0, 0.0, 0.5, 1.0]);
        assert_eq!(e.prefix(99, "test").unwrap().len(), 6);
        assert!(ExpandedKnots::new(&[0.0, 1.0], &[usize::MAX, 1], "test").is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
