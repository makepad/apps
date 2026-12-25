
    use super::*;
    use crate::nurbs::crv_basic::Curve;

    fn line(a: Point3, b: Point3) -> BSplineCurve {
        BSplineCurve::create_line_segment(3, a, b).unwrap()
    }

    fn cubic() -> BSplineCurve {
        let cpts = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.0, NOW),
            CPoint::new(3.0, 2.0, 1.0, NOW),
            CPoint::new(4.0, 0.0, 0.0, NOW),
            CPoint::new(5.0, -1.0, 0.0, NOW),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0];
        BSplineCurve::from_nurb(Curve::new(cpts, 3, u).unwrap(), 3, false)
    }

    #[test]
    fn issue_2009_curve_without_nurb_is_not_shown_degenerate() {
        // tangency-labs/smlib 8843967 (SmBSplineCurve::IsDegenerate): no NURB form, no
        // degeneracy shown (FALSE), where upstream reads a NULL NURB.
        let c = BSplineCurve::new(3);
        assert!(!c.is_degenerate(&Kernel::default(), 1e-6, None).unwrap());
    }

    #[test]
    fn line_is_line() {
        let c = line(Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0));
        let (p, v) = c.is_line(3, 1e-9).unwrap().unwrap();
        assert_eq!(p, Point3::new(0.0, 0.0, 0.0));
        assert_eq!(v, Vec3::new(2.0, 0.0, 0.0));
        let z = BSplineCurve::create_point_curve(Point3::new(1.0, 1.0, 1.0)).unwrap();
        assert!(z.is_line(3, 1e-9).unwrap().is_none());
    }

    #[test]
    fn non_bezier_line_test_samples_the_curve() {
        // a curved cubic: SmCurve::IsLine (co-ported) rejects it
        assert!(cubic().is_line(3, 1e-9).unwrap().is_none());
    }

    /// #36318: a cubic along x from 0 to 8 whose control points are evenly spaced but for one
    /// raised `h` where no sampled point sees it. A cubic B-spline's basis function at an inner
    /// even knot reaches 2/3, so the curve rises to `2 h / 3`: a line within any tolerance over
    /// that, not within one under it.
    #[test]
    fn a_narrow_bump_between_the_sampled_points_is_not_linear() {
        let n = 200_usize;
        let curve = |h: f64| {
            // clamped, its inner knots even; control points at the Greville abscissae, so a
            // flat one is the line at constant speed
            let last = n - 3;
            let mut knots = vec![0.0; 3];
            knots.extend((0..=last).map(|i| 8.0 * i as f64 / last as f64));
            knots.extend([8.0; 3]);
            let points: Vec<CPoint> = (0..n)
                .map(|i| {
                    let x = (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0;
                    CPoint::new(x, if i == 71 { h } else { 0.0 }, 0.0, NOW)
                })
                .collect();
            BSplineCurve::from_nurb(Curve::new(points, 3, knots).unwrap(), 3, false)
        };
        let k = Kernel::default();
        let linear = |h: f64, tol: f64, deviation: bool| {
            let c = crate::curve::curve::p2::Curve::from(curve(h));
            c.is_linear(&k, tol, deviation).unwrap().linear
        };
        for deviation in [false, true] {
            assert!(linear(0.0, 1e-9, deviation));
            for h in [0.3, 1e-3] {
                assert!(!linear(h, 0.66 * h, deviation), "{h}");
                assert!(linear(h, 0.67 * h, deviation), "{h}");
            }
        }
        // (the samples alone still take it for one that may be a line)
        for h in [0.0, 0.3, 1e-3] {
            let c = crate::curve::curve::p2::Curve::from(curve(h));
            assert!(c.may_be_linear(&k, 1e-9).unwrap(), "{h}");
        }
    }

    /// A straight cubic far from the origin, turned: rounding leaves its control points off its
    /// line by about a rounding step of a coordinate (1.8e-12 at 10 000 to 16 000), over a
    /// tolerance of 1e-12. It is linear all the same; one raised 0.003, far over the rounding, is
    /// not, there or further out.
    #[test]
    fn a_straight_spline_far_from_the_origin_is_linear() {
        let (s, c) = (cad_geom::det::sin(0.7), cad_geom::det::cos(0.7));
        let k = Kernel::default();
        let mut off = 0.0_f64;
        for far in [0.0, 5000.0, 20_000.0, 200_000.0] {
            for h in [0.0, 0.003] {
                let points: Vec<CPoint> = (0..40)
                    .map(|i| {
                        let (x, y) = (f64::from(i) / 3.0, if i == 17 { h } else { 0.0 });
                        CPoint::new(c * x - s * y - far, s * x + c * y + 0.3 * far, 0.0, NOW)
                    })
                    .collect();
                let mut knots = vec![0.0; 4];
                knots.extend((1..37).map(f64::from));
                knots.extend([37.0; 4]);
                let (first, last) = (&points[0], &points[39]);
                let start = Vec3::new(first.x, first.y, 0.0);
                let base = Vec3::new(last.x, last.y, 0.0) - start;
                if h == 0.0 {
                    let unit = base / base.length();
                    for p in &points {
                        let d = Vec3::new(p.x, p.y, 0.0) - start;
                        off = off.max((d - unit * d.dot(unit)).length());
                    }
                }
                let b = BSplineCurve::from_nurb(Curve::new(points, 3, knots).unwrap(), 3, false);
                assert_eq!(
                    stays_on_line(&b, start, base, 1e-12).unwrap(),
                    h == 0.0,
                    "{far} {h}"
                );
                let whole = crate::curve::curve::p2::Curve::from(b);
                assert_eq!(
                    whole.is_linear(&k, 1e-9, false).unwrap().linear,
                    h == 0.0,
                    "{far} {h}"
                );
            }
        }
        assert!(
            off > 1e-12,
            "the points are off their line by rounding: {off:e}"
        );
    }

    #[test]
    fn unique_knots_and_c0() {
        let c = cubic();
        assert_eq!(c.number_of_unique_knots().unwrap(), 3);
        assert!(!c.is_piecewise_c0().unwrap());
        assert!(!c.is_intersector_approx().unwrap());
    }

    #[test]
    fn piecewise_c0_rejects_unrepresentable_endpoint_multiplicity() {
        let nurb =
            Curve::new(vec![CPoint::new(0.0, 0.0, 0.0, NOW)], usize::MAX, vec![0.0]).unwrap();
        let c = BSplineCurve::from_nurb(nurb, 3, false);
        assert_eq!(c.is_piecewise_c0(), Ok(false));
    }

    #[test]
    fn elevate_and_reverse() {
        let mut c = line(Point3::new(0.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0));
        c.degree_elevate(3).unwrap();
        assert_eq!(c.degree().unwrap(), 3);
        let e = c.degree_elevate(2).unwrap_err();
        assert_cause(
            &e,
            BSplineFailure::DegreeBelowCurrent {
                given: 2,
                current: 3,
            },
        );
        let ivl = c.natural_interval();
        let r = c.reverse_parameterization(&ivl).unwrap();
        assert_eq!(r, ivl);
        let s = c.evaluate_point(0.0).unwrap();
        assert!((s.x - 3.0).abs() < 1e-12);
    }

    #[test]
    fn join_two_lines() {
        let mut segs = vec![
            line(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            line(Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 0.0)),
        ];
        let j = BSplineCurve::create_by_joining(&mut segs, None).unwrap();
        assert_eq!(j.number_control_points().unwrap(), 3);
        assert_eq!(j.natural_interval(), Extent1d::from_min_max(0.0, 2.0));
        let mut gap = vec![
            line(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
            line(Point3::new(2.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0)),
        ];
        assert!(BSplineCurve::create_by_joining(&mut gap, None).is_err());
        assert!(BSplineCurve::create_by_joining(&mut [], None).is_err());
    }

    /// #33569: the quartic Bezier x(t) = t - 27 t (t - 1/3)(t - 2/3)(t - 1), with x control
    /// values 0, 7/4, -2, 9/4, 1, is at 0, 1/3, 2/3, 1 at the four points `is_line` reads, so it
    /// was boxed by its two ends, x in [0, 1]. It reaches x = 1.2214 near t = 0.9024 and
    /// x = -0.2214 near t = 0.0976: the box covers both. A degree-elevated line, whose control
    /// points are evenly spaced, is still boxed by its ends.
    #[test]
    fn bounding_box_of_a_quartic_through_evenly_spaced_points_covers_its_overshoot() {
        let bezier = |xs: [f64; 5]| {
            let cpts = xs.map(|x| CPoint::new(x, 0.0, 0.0, NOW)).to_vec();
            let u = vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
            BSplineCurve::from_nurb(Curve::new(cpts, 4, u).unwrap(), 3, false)
        };
        let req = BoundingBoxRequest {
            normal: true,
            pseudo: true,
            polar: true,
        };
        let c = bezier([0.0, 1.75, -2.0, 2.25, 1.0]);
        // the curve does pass for a line at four points
        assert!(c.is_line(4, EFF_ZERO).unwrap().is_some());
        let at = c.evaluate_point(0.9024).unwrap();
        assert!((at.x - 1.2214).abs() < 1e-4, "{at:?}");
        let b = c
            .calculate_bounding_box(&c.natural_interval(), req)
            .unwrap();
        let nb = b.normal.unwrap();
        assert!(nb.max().x >= 1.2215 && nb.min().x <= -0.2215, "{nb:?}");
        assert!(b.pseudo.is_some() && b.polar.is_some());
        // a line of degree 4: its ends
        let straight = bezier([0.0, 0.25, 0.5, 0.75, 1.0]);
        let nb = straight
            .calculate_bounding_box(&straight.natural_interval(), req)
            .unwrap()
            .normal
            .unwrap();
        assert_eq!((nb.min().x, nb.max().x), (0.0, 1.0));
    }

    /// A span whose squared extent overflows sets no basis (`MakeUnitOrthoVectors`
    /// fails, `SetBasis` refuses the result), so the caller's basis stays: zero for a
    /// curve cache span (zero-filled slot), the constructor's for a fresh box.
    #[test]
    fn bounding_box_keeps_the_callers_basis_when_none_can_be_set() {
        let c = line(Point3::new(0.77, 0.05, 0.0), Point3::new(1e300, 0.38, 0.0));
        let req = BoundingBoxRequest {
            normal: true,
            pseudo: true,
            polar: false,
        };
        let ivl = c.natural_interval();
        let span = c
            .calculate_bounding_box_onto(&ivl, req, PseudoBox::zero_filled())
            .unwrap();
        assert_eq!(span.pseudo.unwrap().basis(), &[Vec3::ZERO; 3]);
        let fresh = c.calculate_bounding_box(&ivl, req).unwrap();
        assert_eq!(fresh.pseudo.unwrap().basis(), &[Vec3::X, Vec3::Y, Vec3::Z]);
    }

    #[test]
    fn bounding_box_of_cubic() {
        let c = cubic();
        let req = BoundingBoxRequest {
            normal: true,
            pseudo: true,
            polar: true,
        };
        let b = c
            .calculate_bounding_box(&c.natural_interval(), req)
            .unwrap();
        let nb = b.normal.unwrap();
        assert_eq!(nb.min(), Point3::new(0.0, -1.0, 0.0));
        assert_eq!(nb.max(), Point3::new(5.0, 2.0, 1.0));
        assert!(b.pseudo.is_some() && b.polar.is_some());
    }

    #[test]
    fn expert_and_set_control_point() {
        let mut c = cubic();
        let v = c
            .control_points_expert(ControlPointForm::EuclideanRational, 1, 2, 5)
            .unwrap();
        assert_eq!(v, vec![1.0, 2.0, 0.0, 1.0, 0.0, 3.0, 2.0, 1.0, 1.0, 0.0]);
        assert!(c
            .control_points_expert(ControlPointForm::EuclideanRational, 1, 2, 3)
            .is_err());
        c.set_control_point(
            ControlPointForm::EuclideanRational,
            1,
            Point3::new(1.0, 1.0, 1.0),
            2.0,
        )
        .unwrap();
        assert!(c.is_rational().unwrap());
        assert_eq!(
            c.control_points().unwrap()[1],
            CPoint::new(2.0, 2.0, 2.0, 2.0)
        );
        let before = c.control_points().unwrap().to_vec();
        let e = c
            .set_control_point(
                ControlPointForm::EuclideanRational,
                9,
                Point3::new(0.0, 0.0, 0.0),
                1.0,
            )
            .unwrap_err();
        assert_cause(&e, BSplineFailure::ControlPointIndex { index: 9, count: 5 });
        // refused before any weight is touched
        assert_eq!(c.control_points().unwrap(), &before[..]);
    }

    /// `e` is a B-spline failure with `cause`, keeping the status `SM_ERR` it had as a phrase
    /// and the class the cause names.
    fn assert_cause(e: &SolidError, cause: BSplineFailure) {
        use crate::error::nurbs::NurbsFailure;
        assert_eq!(
            e.nurbs_failure(),
            Some(&NurbsFailure::BSpline(cause)),
            "{e:?}"
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
        assert_eq!(e.kind(), cause.kind(), "{e:?}");
    }

    #[test]
    fn match_weights_takes_curves_with_as_many_control_points() {
        let mut c = cubic();
        let other = line(Point3::new(0.0, 0.0, 0.0), Point3::new(3.0, 0.0, 0.0));
        let e = c.match_weights(&other).unwrap_err();
        assert_cause(
            &e,
            BSplineFailure::ControlPointCountsDiffer { ours: 5, theirs: 2 },
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    #[test]
    fn read_ascii() {
        let text = "1\n1\n0\n3\n0 0 0\n1 2 3\n0\n0\n1\n1\n";
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let c = BSplineCurve::read_from_db(&mut db, 3, 30).unwrap();
        assert_eq!(c.dim(), 3);
        assert_eq!(
            c.control_points().unwrap()[1],
            CPoint::new(1.0, 2.0, 3.0, NOW)
        );
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let c = BSplineCurve::read_from_db(&mut db, 2, 30).unwrap();
        assert_eq!(c.dim(), 2);
    }

    #[test]
    fn analytic() {
        let c = cubic();
        assert!(c
            .create_analytic_curve(&Kernel::default(), &c.natural_interval())
            .unwrap()
            .is_none());
        let l = line(Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0));
        let Some(AnalyticCurve::Line(a)) = l
            .create_analytic_curve(&Kernel::default(), &l.natural_interval())
            .unwrap()
        else {
            panic!("expected a line");
        };
        assert_eq!(a.evaluate_point(1.0), Point3::new(2.0, 0.0, 0.0));
    }

    /// A half circle taken ten lengths out each way goes round about ten and a half times. It
    /// is no circular arc: the analytic arc of it would end where its last partial turn ends,
    /// and a point of the circle off that arc would have no solution on a curve that passes
    /// through it every turn (a thickened half disc lost the quarter at one end of its edge).
    /// The half circle itself keeps its arc.
    #[test]
    fn a_curve_that_goes_round_more_than_once_is_no_analytic_arc() {
        let k = Kernel::default();
        let half = Ellipse::new(
            &k,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 180.0),
            5.0,
            5.0,
            &EllipseOptions::default(),
        )
        .unwrap()
        .base()
        .clone();
        let ivl = half.natural_interval();
        assert!(matches!(
            half.create_analytic_curve(&k, &ivl).unwrap(),
            Some(AnalyticCurve::Circle(_))
        ));

        let out = half
            .create_extended_curve(ivl.min() - 10.0 * ivl.length(), ContinuityType::G1G2, true)
            .unwrap()
            .unwrap()
            .create_extended_curve(ivl.max() + 10.0 * ivl.length(), ContinuityType::G1G2, true)
            .unwrap()
            .unwrap();
        let wide = out.natural_interval();
        assert!(out.create_analytic_curve(&k, &wide).unwrap().is_none());
        // a whole turn of it is still a circle
        let turn = Extent1d::from_min_max(0.0, 2.0);
        assert!(matches!(
            out.create_analytic_curve(&k, &turn).unwrap(),
            Some(AnalyticCurve::Circle(_))
        ));
    }

    #[test]
    fn control_points_expert_absurd_stride_is_an_error() {
        // fuzz regression (nurbs.b_spline_curve_p2 fuzz00841): a 2^32 stride aborted
        // the output allocation, and a 2^31 stride over two points (32 GiB, which an
        // overcommitting reservation grants) was zero-filled for 30 s
        let c = cubic();
        let r = c.control_points_expert(ControlPointForm::NonRational, 0, 4, 1 << 62);
        assert!(r.is_err());
        let r = c.control_points_expert(ControlPointForm::NonRational, 0, 1, 1 << 31);
        assert!(
            matches!(
                r,
                Err(SolidError::InvalidInput {
                    reason: "output too large",
                    ..
                })
            ),
            "{r:?}"
        );
        assert!(c
            .control_points_expert(ControlPointForm::NonRational, 0, 4, usize::MAX)
            .is_err());
        assert_eq!(
            c.control_points_expert(ControlPointForm::NonRational, 0, 4, 3)
                .unwrap()
                .len(),
            15
        );
    }

    fn wr37_nonuniform_planar_cubic() -> BSplineCurve {
        let cpts = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.2, 0.0, 0.0, NOW),
            CPoint::new(6.5, 0.0, 0.0, NOW),
            CPoint::new(7.2, 0.0, 0.0, NOW),
            CPoint::new(8.0, 0.0, 0.0, NOW),
            CPoint::new(10.0, 2.0, 0.0, NOW),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.1, 0.6, 1.0, 1.0, 1.0, 1.0];
        BSplineCurve::from_nurb(Curve::new(cpts, 3, u).unwrap(), 3, false)
    }

    fn wr37_exact_offset_point(c: &BSplineCurve, t: f64, normal: Vec3, dist: f64) -> Point3 {
        let pv = c.evaluate(t, 1, true, true).unwrap();
        let binorm = pv[1].cross(normal).unitize().unwrap();
        pv[0] + dist * binorm
    }

    #[test]
    fn wr37_bspline_simple_offset_matches_parameterization() {
        let c = wr37_nonuniform_planar_cubic();
        let k = Kernel::default();

        let tol = 1e-4;
        let normal = Vec3::Z;
        let dist = 0.5;

        let (min_cont, _) = c.calculate_continuities(&k, ANG_TOL_DEG).unwrap();
        assert!((min_cont as i32) > (ContinuityType::C0 as i32));
        assert!(curve_is_arc(&k, &c, 11, tol / 100.0).unwrap().is_none());

        let (off, gap) = c.create_simple_offset(&k, tol, normal, dist, true).unwrap();
        assert!(gap <= tol);

        // The parameterization is matched across the natural interval [0, 1] (WR-37:
        // upstream drops it and passes [0, 0.5] as one Hermite span on the straight
        // y = -dist locus, more than 0.1 from the offset point at t = 0.25).
        assert_eq!(off.form(), BSplineCurveForm::Unspecified);
        let p_exact = wr37_exact_offset_point(&c, 0.25, normal, dist);
        assert!(off.evaluate_point(0.25).unwrap().distance(p_exact) <= tol);
        for i in 0_u32..=100 {
            let t = f64::from(i) / 100.0;
            let p = off.evaluate_point(t).unwrap();
            let p_ref = wr37_exact_offset_point(&c, t, normal, dist);
            assert!(p.distance(p_ref) <= 1.5 * tol);
        }
    }

    /// Without `match_parameterization` the call is upstream's (`bOptCreateAnalytics` and
    /// matching both `false`, as upstream passes them for `false`): the offset lies within
    /// the tolerance of the exact offset locus, though not at matching parameters.
    #[test]
    fn wr37_bspline_simple_offset_unmatched_lies_on_the_offset() {
        let c = wr37_nonuniform_planar_cubic();
        let k = Kernel::default();
        let tol = 1e-4;
        let (dist, normal) = (0.5, Vec3::Z);
        let (off, gap) = c
            .create_simple_offset(&k, tol, normal, dist, false)
            .unwrap();
        assert!(gap <= tol);
        // the exact offset locus as a polyline of 10 000 chords (each under 0.004 long:
        // the cubic's speed is at most 36, its control polygon's first leg over 0.1), whose
        // sag is far below the tolerance
        let locus: Vec<Point3> = (0_u32..=10_000)
            .map(|i| wr37_exact_offset_point(&c, f64::from(i) / 10_000.0, normal, dist))
            .collect();
        let to_chord = |p: Point3, a: Point3, b: Point3| {
            let ab = b - a;
            let s = ((p - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
            p.distance(a + s * ab)
        };
        for i in 0_u32..=100 {
            let p = off.evaluate_point(f64::from(i) / 100.0).unwrap();
            let d = locus
                .windows(2)
                .map(|w| to_chord(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min);
            assert!(d <= 1.5 * tol, "t = {}: {d}", f64::from(i) / 100.0);
        }
    }

    #[test]
    fn wr37_linear_bspline_and_ellipse_simple_offset_with_match_parameterization() {
        let k = Kernel::default();
        let tol = 1e-4;

        // A linear B-spline produces a single-span cubic Hermite B-spline (not an arc).
        let l = line(Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 0.0, 0.0));
        assert_eq!(l.form(), BSplineCurveForm::PolylineForm);
        let (l_off, l_gap) = l.create_simple_offset(&k, tol, Vec3::Z, 1.0, true).unwrap();
        assert_eq!(l_gap, 0.0);
        assert_eq!(l_off.form(), BSplineCurveForm::Unspecified);
        assert_eq!(l_off.degree().unwrap(), 3);
        assert_eq!(l_off.number_control_points().unwrap(), 4);
        for i in 0_u32..=4 {
            let t = f64::from(i) / 4.0;
            let expected = Point3::new(4.0 * t, -1.0, 0.0);
            assert!(l_off.evaluate_point(t).unwrap().distance(expected) < 1e-12);
        }

        // Non-circular Ellipse::create_simple_offset delegates to BSplineCurve.
        let frame = Axis2Placement::IDENTITY;
        let deg_ivl = Extent1d::from_min_max(0.0, 180.0);
        let ell = Ellipse::create_canonical(&k, &frame, 6.0, 1.0, Some(&deg_ivl), None);
        let ell = ell.unwrap();
        let r_ell = ell.create_simple_offset(&k, tol, Vec3::Z, 0.25, true);
        let (ell_off, ell_gap) = r_ell.unwrap();
        assert!(ell_gap <= tol);
        let ivl = ell.base().natural_interval();
        for i in 0_u32..=40 {
            let t = ivl.evaluate(f64::from(i) / 40.0);
            let p_off = ell_off.evaluate_point(&k, t).unwrap();
            let p_ref = wr37_exact_offset_point(ell.base(), t, Vec3::Z, 0.25);
            assert!(p_off.distance(p_ref) <= 2.0 * tol);
        }
    }

    #[test]
    fn nonrational_segment_recognition_debits_only_the_branch_it_runs() {
        use crate::geom::context::ProofWork;
        let source = line(Point3::ZERO, Point3::new(2.0, 0.0, 0.0));
        let interval = source.natural_interval();
        let mut query = Kernel::default();
        // The actual path has three native Point calls (1305 each for p1/K4),
        // 512 setup,522 direct-control IsLine and two125 Line evaluations:5199.
        // The old nine-D1 reservation alone exceeds19000, so8192 separates
        // actual branch work without changing the operation's2M allowance.
        let work = ProofWork::new(8192);
        query.context.set_proof_work(Some(work.clone()));
        let analytic = source
            .create_analytic_curve(&query, &interval)
            .unwrap()
            .unwrap();
        assert!(matches!(analytic, AnalyticCurve::Line(_)));
        assert!(!work.is_disabled());
        assert_eq!(
            analytic.evaluate_point(interval.min()).unwrap(),
            Point3::ZERO
        );
        assert_eq!(
            analytic.evaluate_point(interval.max()).unwrap(),
            Point3::new(2.0, 0.0, 0.0)
        );
    }

    #[test]
    fn rational_segment_recognition_keeps_the_sampled_work_reservation() {
        use crate::geom::context::ProofWork;
        let raw = Curve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(2.0, 0.0, 0.0, 2.0),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let source = BSplineCurve::from_nurb(raw, 3, false);
        assert!(source.is_rational().unwrap());
        let mut query = Kernel::default();
        let work = ProofWork::new(8192);
        query.context.set_proof_work(Some(work.clone()));
        assert!(matches!(
            source.create_analytic_curve(&query, &source.natural_interval()),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
