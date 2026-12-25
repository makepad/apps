
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;
    use std::f64::consts::PI;

    /// A non-rational 3D curve of degree `p` through `pts` with `knots`.
    fn curve(p: usize, pts: &[[f64; 3]], knots: &[f64]) -> BSplineCurve {
        let n = pts.len() - 1;
        let mut cur = allocate_nurb_curve(n, p, knots.len() - 1).unwrap();
        for (d, s) in cur.cpts_mut().iter_mut().zip(pts) {
            *d = CPoint::new(s[0], s[1], s[2], NOW);
        }
        cur.knots_mut().copy_from_slice(knots);
        BSplineCurve::from_nurb(cur, 3, false)
    }

    fn quad() -> BSplineCurve {
        curve(
            2,
            &[
                [0.0, 0.0, 0.0],
                [1.0, 2.0, 0.0],
                [3.0, 2.0, 0.0],
                [4.0, 0.0, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
        )
    }

    #[test]
    fn control_point_forms() {
        let c = quad();
        let (p, w) = c.control_point(ControlPointForm::NonRational, 1).unwrap();
        assert_eq!(p, Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(w, 1.0);
        let (p, w) = c
            .control_point(ControlPointForm::EuclideanRational, 3)
            .unwrap();
        assert_eq!(p, Vec3::new(4.0, 0.0, 0.0));
        assert_eq!(w, 1.0);
        assert!(c.control_point(ControlPointForm::NonRational, 9).is_err());
    }

    #[test]
    fn scale_trans_rot_moves_ends() {
        let c = quad();
        let r = c
            .create_by_scale_trans_rot(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0), 0.0)
            .unwrap();
        let (p, _) = r.control_point(ControlPointForm::NonRational, 0).unwrap();
        assert_eq!(p, Vec3::new(0.0, 0.0, 1.0));
        let (p, _) = r.control_point(ControlPointForm::NonRational, 3).unwrap();
        assert_eq!(p, Vec3::new(4.0, 0.0, 1.0));
    }

    #[test]
    fn on_plane_and_off_plane() {
        let c = quad();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let on = c
            .is_on_plane(Vec3::new(0.0, 0.0, 5.0), z, 1e-6, None)
            .unwrap();
        assert!(!on.on_plane);
        assert_eq!(on.max_dist, None);
        // on the plane the SmLine test is reached (false for a plain B-spline)
        let on = c.is_on_plane(Vec3::default(), z, 1e-6, None).unwrap();
        assert!(on.on_plane);
    }

    #[test]
    fn issue_2009_trim_gap_unfixed_without_end_points() {
        // tangency-labs/smlib 8843967 (SmBSplineCurve::TrimGap): an end point that
        // cannot be evaluated leaves the gap unfixed (0); upstream measures the gap
        // between unset points, finds none and reports the curves joined.
        let on = Kernel::default();
        let mut a = BSplineCurve::new(3);
        assert!(a.evaluate_point(0.0).is_err());
        let mut b = curve(
            1,
            &[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        assert!(!a.trim_gap(&on, &mut b, GapFix::Both, 0.1).unwrap());
    }

    #[test]
    fn trim_gap_early_exits() {
        let k = Kernel::default();
        let mut a = curve(
            1,
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        let mut b = curve(
            1,
            &[[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        assert!(a.trim_gap(&k, &mut b, GapFix::Both, 0.1).unwrap());
        let mut c = curve(
            1,
            &[[3.0, 0.0, 0.0], [4.0, 1.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        assert!(!a.trim_gap(&k, &mut c, GapFix::Both, 0.1).unwrap());
    }

    #[test]
    fn join_with_gap_too_large() {
        let k = &Kernel::default();
        let mut a = quad();
        let mut b = curve(
            1,
            &[[9.0, 0.0, 0.0], [10.0, 0.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        let e = a.join_with(k, true, &mut b, false, Some(0.01)).unwrap_err();
        // the end (4, 0, 0) of `quad` and the start (9, 0, 0) of the line are 5 apart
        match e.nurbs_failure() {
            Some(crate::error::nurbs::NurbsFailure::BSpline(BSplineFailure::EndsApart {
                distance,
                tolerance,
            })) => {
                assert!((distance - 5.0).abs() < 1e-12, "{distance}");
                assert_eq!(*tolerance, 0.01);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    #[test]
    fn join_with_keeps_the_join_construction_error_as_its_cause() {
        let k = &Kernel::default();
        // two lines at an angle, 0.005 apart: within the caller's gap tolerance (0.01), so
        // join_with reaches CreateByJoining, which refuses ends that far apart
        let mut a = curve(
            1,
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        let mut b = curve(
            1,
            &[[1.005, 0.0, 0.0], [1.005, 1.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        let e = a.join_with(k, true, &mut b, false, Some(0.01)).unwrap_err();
        assert_eq!(
            e.nurbs_failure(),
            Some(&crate::error::nurbs::NurbsFailure::BSpline(
                BSplineFailure::JoinNotBuilt
            ))
        );
        // the class is the cause's: an argument check, neither a defect nor a refusal
        assert!(!e.is_defect() && !e.is_refusal(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        let cause = e.cause().expect("the join construction's error is kept");
        assert!(
            cause.to_string().contains("segments not end to end"),
            "{cause}"
        );
    }

    #[test]
    fn join_with_curves() {
        let k = &Kernel::default();
        // two lines at an angle: joined by CreateByJoining
        let mut a = curve(
            1,
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        let mut b = curve(
            1,
            &[[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        a.join_with(k, true, &mut b, false, Some(0.01)).unwrap();
        let e = a.ends().unwrap();
        assert_eq!(e.start, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(e.end, Vec3::new(1.0, 1.0, 0.0));
        // collinear lines reach the SmLine test (false for plain B-splines)
        let mut c = curve(
            1,
            &[[1.0, 1.0, 0.0], [1.0, 2.0, 0.0]],
            &[0.0, 0.0, 1.0, 1.0],
        );
        let r = b.join_with(k, true, &mut c, false, Some(0.01));
        assert!(!matches!(
            r,
            Err(SolidError::Unported {
                unit: "curve.curve_p2",
                ..
            })
        ));
    }

    // C(t) = (width * (t - 1/2), (t - 1/2)^2, 0), with minimum
    // curvature radius width^2 / 2 at t = 1/2 and nonzero speed width.
    fn curvature_test_parabola(dim: u64, width: f64) -> BSplineCurve {
        let mut c = curve(
            2,
            &[
                [-width / 2.0, 0.25, 0.0],
                [0.0, -0.25, 0.0],
                [width / 2.0, 0.25, 0.0],
            ],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        c.dim = dim;
        c
    }

    #[test]
    fn assert_valid_reports_tiny_curvature_radius_in_2d_and_3d() {
        let k = Kernel::default();
        let width = 0.001;
        for (dim, test_index) in [(2, 13), (3, 14)] {
            let c = curvature_test_parabola(dim, width);
            for level_given in [true, false] {
                let mut list = AssertArray::new();
                assert!(!c
                    .assert_valid(&k, Some(&mut list), level_given, ObjectKey(42))
                    .unwrap());
                let reports: Vec<_> = list
                    .reports()
                    .iter()
                    .filter(|r| r.test_index == test_index)
                    .collect();
                assert_eq!(reports.len(), 1);
                let report = reports[0];
                let radius = width * width / 2.0;
                assert!((report.value - radius).abs() <= 1e-9 * radius, "{report:?}");
                assert!((report.owner_param.x - 0.5).abs() <= 1e-9, "{report:?}");
                assert!(report.value < report.tol3d);
                assert_eq!(report.owner_param.y, 0.0);
                // This curve is regular: only the curvature check should fail.
                assert_eq!(list.len(), 1, "{list:?}");
            }
            assert!(!c.assert_valid(&k, None, true, ObjectKey(42)).unwrap());
        }
    }

    /// The parabola `x = y^2 / (2 radius)`, `x` from 0 to `length`, whose least radius of
    /// curvature is `radius`, at its tip: written with degree 2, or raised to degree 4.
    fn tip_parabola(dim: u64, length: f64, radius: f64, quartic: bool) -> BSplineCurve {
        let (l, h) = (length, (2.0 * radius * length).sqrt());
        let mut c = if quartic {
            // c1 = (b0 + b1) / 2, c2 = (b0 + 4 b1 + b2) / 6, c3 = (b1 + b2) / 2 of the
            // quadratic's b0, b1, b2
            curve(
                4,
                &[
                    [l, -h, 0.0],
                    [0.0, -h / 2.0, 0.0],
                    [-l / 3.0, 0.0, 0.0],
                    [0.0, h / 2.0, 0.0],
                    [l, h, 0.0],
                ],
                &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            )
        } else {
            curve(
                2,
                &[[l, -h, 0.0], [-l, 0.0, 0.0], [l, h, 0.0]],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
        };
        c.dim = dim;
        c
    }

    /// #29630: a radius is held to a ten-thousandth of the size of the curve, not of its
    /// control points' box. The tip is the reported cut's: 2.3931 long with a radius of
    /// 7.55 * 0.0002 / 4.7862 = 3.1549e-4. Its box has the diagonal
    /// sqrt(2.3931^2 + 8 * 3.1549e-4 * 2.3931) = 2.3944, so it is held to 2.3944e-4; the
    /// degree 4 control points are 4/3 as long and gave 3.1918e-4. A tip of radius 2.3e-4 is
    /// below its curve's own 2.3940e-4 and is reported, with that tolerance, in both forms.
    #[test]
    fn issue_29630_a_radius_is_held_to_the_curves_own_size() {
        let k = Kernel::default();
        let length = 2.3931;
        for (dim, test_index) in [(2, 13), (3, 14)] {
            for quartic in [false, true] {
                let c = tip_parabola(dim, length, 7.55 * 0.0002 / 4.7862, quartic);
                let mut list = AssertArray::new();
                let ok = c.assert_valid(&k, Some(&mut list), true, ObjectKey(1));
                assert!(ok.unwrap() && list.is_empty(), "{dim}D: {list:?}");

                let radius = 2.3e-4;
                let c = tip_parabola(dim, length, radius, quartic);
                let ok = c.assert_valid(&k, Some(&mut list), true, ObjectKey(1));
                assert!(!ok.unwrap(), "{dim}D, quartic {quartic}");
                let [report] = list.reports() else {
                    panic!("{list:?}")
                };
                assert_eq!(report.test_index, test_index);
                assert!((report.value - radius).abs() < 1e-6 * radius, "{report:?}");
                let tol = (length * length + 8.0 * radius * length).sqrt() / 1e4;
                // the box is certified from above, to a millionth of the control box a side
                assert!(
                    report.tol3d >= tol * (1.0 - 1e-12) && report.tol3d < tol * (1.0 + 1e-5),
                    "{report:?} against {tol}"
                );
            }
        }
    }

    #[test]
    fn assert_valid_accepts_regular_curvature_and_linear_empty_analysis() {
        let k = Kernel::default();
        for dim in [2, 3] {
            let c = curvature_test_parabola(dim, 0.02);
            let mut list = AssertArray::new();
            assert!(c
                .assert_valid(&k, Some(&mut list), true, ObjectKey(1))
                .unwrap());
            assert!(list.is_empty());
            let mut line = curve(
                1,
                &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
                &[0.0, 0.0, 1.0, 1.0],
            );
            line.dim = dim;
            assert!(line
                .assert_valid(&k, Some(&mut list), true, ObjectKey(1))
                .unwrap());
            assert!(list.is_empty());
        }
    }

    #[test]
    fn assert_valid_accepts_straight_span_joined_to_regular_bend() {
        let k = Kernel::default();
        // A straight quadratic span followed by a C1 quadratic bend. The radius
        // is infinite on the straight span and at least 1/2 on the bend.
        let c = curve(
            2,
            &[
                [0.0, 0.0, 0.0],
                [0.5, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.5, 0.0, 0.0],
                [2.0, 1.0, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
        );
        let mut list = AssertArray::new();
        assert!(
            c.assert_valid(&k, Some(&mut list), true, ObjectKey(1))
                .unwrap(),
            "{list:?}"
        );
        assert!(list.is_empty());
    }

    #[test]
    fn assert_valid_reports_bad_knots() {
        let k = Kernel::default();
        let mut cur = allocate_nurb_curve(2, 1, 4).unwrap();
        for (i, d) in cur.cpts_mut().iter_mut().enumerate() {
            *d = CPoint::new(i as f64, 0.0, 0.0, NOW);
        }
        // start multiplicity 1 (not p + 1 = 2)
        cur.knots_mut().copy_from_slice(&[0.0, 0.5, 0.7, 1.0, 1.0]);
        let c = BSplineCurve::from_nurb(cur, 3, true);
        let mut list = AssertArray::new();
        let ok = c
            .assert_valid(&k, Some(&mut list), true, ObjectKey(7))
            .unwrap();
        assert!(!ok);
        assert_eq!(list.len(), 1);
        assert_eq!(list.get(0).map(|r| r.test_index), Some(1));
        // no NURB: test 0
        let e = BSplineCurve::new(3);
        let mut list = AssertArray::new();
        assert!(!e
            .assert_valid(&k, Some(&mut list), true, ObjectKey(1))
            .unwrap());
        assert_eq!(list.get(0).map(|r| r.test_index), Some(0));
        // the base checks pass (no owner); test 0 still fails
        assert!(!e.assert_valid(&k, None, false, ObjectKey(1)).unwrap());
    }

    /// tangency-labs/solidcore#475 (WR-382): tests 13/14 (an extremely small radius of
    /// curvature) compare the minimum radius before it is read upstream, so they never
    /// fire; here it is read first. A quadratic with a sharp bend: radius 1/h = 1e-3 at its
    /// middle against a tolerance of about h / 20000 = 0.05.
    #[test]
    fn issue_475_min_radius_of_curvature_test() {
        let k = Kernel::default();
        let h = 1000.0;
        let c = curve(
            2,
            &[[-1.0, 0.0, 0.0], [0.0, h, 0.0], [1.0, 0.0, 0.0]],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let tests = |k: &Kernel| {
            let mut list = AssertArray::new();
            let ok = c
                .assert_valid(k, Some(&mut list), true, ObjectKey(3))
                .unwrap();
            let idx: Vec<_> = (0..list.len())
                .filter_map(|i| list.get(i).map(|r| r.test_index))
                .collect();
            (ok, idx)
        };
        let (ok, idx) = tests(&k);
        assert!(!ok && idx.contains(&14), "{idx:?}");
    }

    #[test]
    fn subdivide_single_span() {
        let k = Kernel::default();
        let c = curve(
            2,
            &[[0.0, 0.0, 0.0], [1.0, 2.0, 0.0], [3.0, 2.0, 0.0]],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let parts = c
            .subdivide_at_discontinuity(&k, ContinuityType::C0, 1.0)
            .unwrap();
        assert_eq!(parts.len(), 1);
    }

    #[test]
    fn segment_line_sample_count_is_bounded() {
        // fuzz regression (nurbs.b_spline_curve_p3 fuzz00318): i64::MAX samples on a
        // straight curve ran for hours
        let c = curve(
            2,
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
        );
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        assert!(c.is_segment_line(&ivl, 10, 1e-6).unwrap().is_line);
        assert!(c.is_segment_line(&ivl, u64::MAX, 1e-6).is_err());
        assert!(c
            .is_segment_line(&ivl, MAX_SEGMENT_SAMPLES + 1, 1e-6)
            .is_err());
    }

    /// The exact rational trim of a circle of radius `r` about `(cx, cy)` on a plane
    /// spanning `sx` x `sy` over `[0,1]^2`, and that plane: in (u, v) an ellipse
    /// `sy / sx` times as wide as it is long.
    fn circle_trim_on_plane(
        (cx, cy, r): (f64, f64, f64),
        (sx, sy): (f64, f64),
    ) -> (BSplineCurve, Surface) {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let s = 2.0_f64.sqrt();
        let control: Vec<Vec3> = (0..9_i32)
            .map(|i| {
                let t = f64::from(i) * PI / 4.0;
                let scale = if i % 2 == 1 { s } else { 1.0 };
                Vec3::new(
                    (cx + scale * r * det::cos(t)) / sx,
                    (cy + scale * r * det::sin(t)) / sy,
                    0.0,
                )
            })
            .collect();
        let w = 0.5_f64.sqrt();
        let trim = BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 2,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 2, 2, 2, 3],
            knots: &[0.0, 0.25, 0.5, 0.75, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0]),
            trim: None,
        })
        .unwrap();
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(sx, 0.0, 0.0),
                Vec3::new(0.0, sy, 0.0),
                Vec3::new(sx, sy, 0.0),
            )
            .unwrap(),
        );
        (trim, plane)
    }

    /// The failed test indices of `trim`'s `AssertValid` on `surface`.
    fn failed_tests(k: &Kernel, trim: &BSplineCurve, surface: Option<&Surface>) -> Vec<u64> {
        let mut list = AssertArray::new();
        trim.assert_valid_on(k, Some(&mut list), true, ObjectKey(5), surface)
            .unwrap();
        (0..list.len())
            .filter_map(|i| list.get(i).map(|r| r.test_index))
            .collect()
    }

    /// WR-560 (fork tangency-labs/smlib b4f8c57, #891 item 2): the exact trim of a r 1
    /// circle on a plane spanning 600 x 3 is an ellipse 200 times as long as it is wide
    /// in (u, v), of radius 8.3e-6 at its ends against a tolerance of about 6.7e-5; on
    /// the plane it is the circle of radius 1.
    #[test]
    fn issue_891_uv_trim_radius_is_measured_on_its_surface() {
        let k = Kernel::default();
        let (trim, plane) = circle_trim_on_plane((300.0, 1.5, 1.0), (600.0, 3.0));
        let idx = failed_tests(&k, &trim, Some(&plane));
        assert!(!idx.contains(&13), "{idx:?}");
        // a curve that is no face's trim is tested as it is
        let idx = failed_tests(&k, &trim, None);
        assert!(idx.contains(&13), "{idx:?}");
    }

    /// A cubic UV trim (one Bezier piece over `[0, 1]`) on a plane spanning `sx` x `sy`
    /// over `[0,1]^2`, through the 3D control points `pts` (z = 0) mapped into (u, v),
    /// and that plane.
    fn cubic_trim_on_plane(pts: &[[f64; 2]; 4], (sx, sy): (f64, f64)) -> (BSplineCurve, Surface) {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let control: Vec<Vec3> = pts
            .iter()
            .map(|p| Vec3::new(p[0] / sx, p[1] / sy, 0.0))
            .collect();
        let trim = BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 3,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 4],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(sx, 0.0, 0.0),
                Vec3::new(0.0, sy, 0.0),
                Vec3::new(sx, sy, 0.0),
            )
            .unwrap(),
        );
        (trim, plane)
    }

    /// #23062: test 11 of a UV trim reads its speed on its surface. On a plane spanning
    /// 100000 x 1, a cubic arch 0.4 wide and 0.4 high is, in (u, v), 100000 times
    /// narrower than it is high. Across its top it runs along u at 6e-6 in (u, v), under
    /// its raw tolerance of 3e-5. On the plane it is the arch itself, which nowhere moves
    /// slower than 0.6, against a tolerance of 5e-5 there: the bound on the image's speed
    /// proves that, and test 11 passes over the raw solution.
    #[test]
    fn issue_23062_uv_trim_speed_is_measured_on_its_surface() {
        let k = Kernel::default();
        let arch = [
            [50_000.0, 0.3],
            [50_000.0, 0.7],
            [50_000.4, 0.7],
            [50_000.4, 0.3],
        ];
        let (trim, plane) = cubic_trim_on_plane(&arch, (100_000.0, 1.0));
        let idx = failed_tests(&k, &trim, Some(&plane));
        assert!(!idx.contains(&11), "{idx:?}");
        // a curve that is no face's trim is tested as it is
        let idx = failed_tests(&k, &trim, None);
        assert!(idx.contains(&11), "{idx:?}");
    }

    /// #23062 (review): the constant metric of the trim's middle decides nothing. On the
    /// regular surface `S(u, v) = (u + 16 u^3 / (3 e^3), v, 0)`, `e = 1e-6`, the trim
    /// `c(t) = (e (t - 1/4), (t - 1/4)^2)` mapped by the metric at its middle (where
    /// `|S_u|` is about 1e6) moves at about 1 or more, but at `t = 1/4` (where
    /// `|S_u|` is 1) its image moves at 1e-6, far below the tolerance on the surface
    /// (about 1e-4). Test 11 reports it, as it does in raw (u, v).
    #[test]
    fn issue_23062_a_trim_whose_image_slows_off_its_middle_is_reported() {
        use crate::nurbs::b_spline_curve::KnotType as SurfaceKnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        let k = Kernel::default();
        let e = 1e-6_f64;
        let c = 16.0 / (3.0 * e * e * e);
        let (a, b) = (-e / 4.0, 3.0 * e / 4.0);
        // x(u) = u + c u^3 over [a, b] as a cubic Bezier: its blossom at a and b
        let blossom = |x: [f64; 3]| (x[0] + x[1] + x[2]) / 3.0 + c * x[0] * x[1] * x[2];
        let xs = [
            blossom([a, a, a]),
            blossom([a, a, b]),
            blossom([a, b, b]),
            blossom([b, b, b]),
        ];
        let control: Vec<Point3> = xs
            .iter()
            .flat_map(|&x| [Point3::new(x, 0.0, 0.0), Point3::new(x, 1.0, 0.0)])
            .collect();
        let surface = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 3,
                v_degree: 1,
                control_points: &control,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[4, 4],
                v_multiplicities: &[2, 2],
                u_knots: &[a, b],
                v_knots: &[0.0, 1.0],
                knot_type: SurfaceKnotType::Unspecified,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        );
        // c(t) = (e (t - 1/4), (t - 1/4)^2) on [0, 1] as a quadratic Bezier
        let trim = uv_bezier(&[[a, 1.0 / 16.0], [e / 4.0, -3.0 / 16.0], [b, 9.0 / 16.0]]);
        let idx = failed_tests(&k, &trim, Some(&surface));
        assert!(idx.contains(&11), "{idx:?}");
        let idx = failed_tests(&k, &trim, None);
        assert!(idx.contains(&11), "{idx:?}");
    }

    /// A rational quadratic B-spline of dimension `dim` with `points`, `weights` and the
    /// distinct `knots` `0, 1, .., n` (each interior one twice): one Bezier segment per span.
    fn conic_chain(dim: u64, points: &[Vec3], weights: &[f64]) -> BSplineCurve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let spans = (points.len() - 1) / 2;
        let knots: Vec<f64> = (0..=spans).map(|i| i as f64).collect();
        let mut mults = vec![2; spans + 1];
        mults[0] = 3;
        mults[spans] = 3;
        BSplineCurve::create_canonical(&CanonicalData {
            dim,
            degree: 2,
            control_points: points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &mults,
            knots: &knots,
            knot_type: KnotType::Unspecified,
            weights: Some(weights),
            trim: None,
        })
        .unwrap()
    }

    /// The curves the bound tests run on: circles (2d, and tilted in 3d), the exact trims of
    /// circles on planes of several sizes as they are and mapped onto their planes, and arcs
    /// of an ellipse, a parabola and a hyperbola.
    fn conic_cases(k: &Kernel) -> Vec<(String, BSplineCurve)> {
        let w = 0.5_f64.sqrt();
        let quarter = [
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ];
        let mut cases = vec![
            (
                "quarter circle".to_string(),
                conic_chain(2, &quarter, &[1.0, w, 1.0]),
            ),
            (
                "ellipse arc".to_string(),
                conic_chain(2, &quarter, &[1.0, 0.3, 1.0]),
            ),
            (
                "parabola arc".to_string(),
                conic_chain(2, &quarter, &[1.0, 1.0, 1.0]),
            ),
            (
                "hyperbola arc".to_string(),
                conic_chain(2, &quarter, &[1.0, 2.5, 1.0]),
            ),
            (
                "unequal end weights".to_string(),
                conic_chain(2, &quarter, &[0.5, 0.9, 2.0]),
            ),
            (
                "polyline".to_string(),
                curve(
                    1,
                    &[
                        [0.0, 0.0, 0.0],
                        [2.0, 0.0, 0.0],
                        [2.0, 3.0, 0.0],
                        [5.0, 7.0, 0.0],
                    ],
                    &[0.0, 0.0, 1.0, 1.5, 4.0, 4.0],
                ),
            ),
            (
                "tilted 3d quarter circle".to_string(),
                conic_chain(
                    3,
                    &[
                        Vec3::new(1.0, 0.0, 0.0),
                        Vec3::new(1.0, 0.6, 0.8),
                        Vec3::new(0.0, 0.6, 0.8),
                    ],
                    &[1.0, w, 1.0],
                ),
            ),
        ];
        for (centre, plane) in [
            ((0.5, 0.5, 0.2), (1.0, 1.0)),
            ((50.0, 50.0, 1.5), (100.0, 100.0)),
            ((300.0, 1.5, 1.0), (600.0, 3.0)),
            ((2250.0, 2250.0, 0.003), (4500.0, 4500.0)),
        ] {
            let (trim, surface) = circle_trim_on_plane(centre, plane);
            let domain = trim.natural_interval();
            if let Some(l) = trim_metric(k, &trim, true, Some(&surface), &domain).unwrap() {
                if let Some(mapped) = mapped_trim(&trim, l) {
                    cases.push((format!("trim {centre:?} on {plane:?}, mapped"), mapped));
                }
            }
            cases.push((format!("trim {centre:?} on {plane:?}"), trim));
        }
        cases
    }

    /// The speed and the radius of curvature of `c` at `t`.
    fn speed_and_radius(c: &BSplineCurve, t: f64) -> (f64, f64) {
        let d = c.evaluate(t, 2, false, false).unwrap();
        let (d1, d2) = (d[1], d[2]);
        let turn = d1.cross(d2).length();
        let speed = d1.length();
        (
            speed,
            if turn > 0.0 {
                det::powi(speed, 3) / turn
            } else {
                f64::INFINITY
            },
        )
    }

    /// tangency-labs/solidcraft#11574: [`span_bounds`] is a lower bound of the speed
    /// and of the radius of curvature over the whole curve, sampled at 2001 parameters of
    /// each case; and it is `None` for a curve that is not made of rational quadratic
    /// Bezier segments.
    #[test]
    fn span_bounds_are_lower_bounds() {
        let k = Kernel::default();
        for (name, c) in conic_cases(&k) {
            let b = span_bounds(c.nurb.as_ref().unwrap()).unwrap();
            assert!(b.speed > 0.0 && b.radius > 0.0, "{name}: {b:?}");
            assert_eq!(b.radius.is_infinite(), name == "polyline", "{name}: {b:?}");
            let domain = c.natural_interval();
            let (mut speed, mut radius) = (f64::INFINITY, f64::INFINITY);
            for i in 0..=2000 {
                let t = domain.min() + domain.length() * f64::from(i) / 2000.0;
                let (s, r) = speed_and_radius(&c, t);
                speed = speed.min(s);
                radius = radius.min(r);
            }
            assert!(
                b.speed <= speed * (1.0 + 1e-12),
                "{name}: speed {} > {speed}",
                b.speed
            );
            assert!(
                b.radius <= radius * (1.0 + 1e-12),
                "{name}: radius {} > {radius}",
                b.radius
            );
        }
        // a cubic, and a quadratic whose interior knot joins its spans smoothly: not
        // segments of degree 1 or 2
        assert!(span_bounds(
            curve(
                3,
                &[
                    [0.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [2.0, 1.0, 0.0],
                    [3.0, 0.0, 0.0]
                ],
                &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
            )
            .nurb
            .as_ref()
            .unwrap()
        )
        .is_none());
        assert!(span_bounds(quad().nurb.as_ref().unwrap()).is_none());
    }

    /// #11574 for every degree: [`enclosed_bounds`] is a lower bound of the speed and of the
    /// radius of curvature of cubics (one span, two spans joined C2, a knot of multiplicity
    /// 2, a sub-domain), sampled at 2001 parameters; and it is `None` where the speed reaches
    /// 0 (a cusp), so the search runs there.
    #[test]
    fn enclosed_bounds_are_lower_bounds() {
        let p4 = [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [2.0, 1.0, 0.5],
            [3.0, 0.0, 0.0],
        ];
        let p6 = [
            [0.0, 0.0, 0.0],
            [10.0, 4.0, 0.0],
            [20.0, -3.0, 1.0],
            [30.0, 5.0, 2.0],
            [40.0, 0.0, 0.0],
            [55.0, 2.0, -1.0],
        ];
        let cases = [
            (
                "one span",
                curve(3, &p4, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]),
            ),
            (
                "C2 spans",
                curve(3, &p6, &[0.0, 0.0, 0.0, 0.0, 0.3, 0.6, 1.0, 1.0, 1.0, 1.0]),
            ),
            (
                "C1 knot",
                curve(3, &p6, &[0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0]),
            ),
        ];
        for (name, c) in &cases {
            for domain in [c.natural_interval(), Extent1d::from_min_max(0.2, 0.7)] {
                let b = enclosed_bounds(c, &domain, 1.0e9, 1.0e9).unwrap();
                assert!(b.speed > 0.0 && b.radius > 0.0, "{name}: {b:?}");
                let (mut speed, mut radius) = (f64::INFINITY, f64::INFINITY);
                for i in 0..=2000 {
                    let t = domain.min() + domain.length() * f64::from(i) / 2000.0;
                    let (s, r) = speed_and_radius(c, t);
                    speed = speed.min(s);
                    radius = radius.min(r);
                }
                assert!(
                    b.speed <= speed * (1.0 + 1e-12),
                    "{name}: speed {} > {speed}",
                    b.speed
                );
                assert!(
                    b.radius <= radius * (1.0 + 1e-12),
                    "{name}: radius {} > {radius}",
                    b.radius
                );
            }
        }
        // a cusp: the middle control points swapped, so C' vanishes inside the span
        let cusp = curve(
            3,
            &[
                [0.0, 0.0, 0.0],
                [3.0, 3.0, 0.0],
                [0.0, 3.0, 0.0],
                [3.0, 0.0, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        );
        assert!(enclosed_bounds(&cusp, &cusp.natural_interval(), 0.0, 0.0).is_none());
    }

    /// tangency-labs/solidcraft#11574: no solution of the first-derivative or of the
    /// radius-of-curvature search has a value below [`span_bounds`]'s bound, so a curve
    /// whose bound clears the test's tolerance has no solution the test could fail, and
    /// skipping the search changes no verdict.
    #[test]
    fn no_search_solution_lies_below_the_span_bounds() {
        let k = Kernel::default();
        for (name, c) in conic_cases(&k) {
            let b = span_bounds(c.nurb.as_ref().unwrap()).unwrap();
            let domain = c.natural_interval();
            let sep = domain.length() / 20.0;
            let (_, speeds) = global_property_analysis(
                &k,
                &c,
                &domain,
                CurveProperty::MinimizeFirstDerivative,
                sep,
            )
            .unwrap();
            for s in &speeds {
                let (speed, _) = speed_and_radius(&c, s.param(0).unwrap());
                assert!(
                    b.speed <= speed * (1.0 + 1e-12),
                    "{name}: speed {} > {speed}",
                    b.speed
                );
            }
            let (_, radii) = global_property_analysis(
                &k,
                &c,
                &domain,
                CurveProperty::MinimizeRadiusOfCurvature,
                sep,
            )
            .unwrap();
            for s in &radii {
                let (_, radius) = speed_and_radius(&c, s.param(0).unwrap());
                assert!(
                    b.radius <= radius * (1.0 + 1e-12),
                    "{name}: radius {} > {radius}",
                    b.radius
                );
                assert!(
                    b.radius <= s.solution_value * (1.0 + 1e-12),
                    "{name}: radius {} > {}",
                    b.radius,
                    s.solution_value
                );
            }
        }
    }

    /// A quadratic span whose weights are all near `1e-200` (their products underflow
    /// unscaled) has the bounds of the same span with weights near 1, below its least speed
    /// and radius: the weights are scaled by their largest first.
    #[test]
    fn span_bounds_hold_for_weights_whose_products_underflow() {
        let points = [
            Vec3::new(-0.0005, 0.25, 0.0),
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(0.0005, 0.25, 0.0),
        ];
        // a rational span (equal weights are stored as a polynomial one)
        let plain = conic_chain(2, &points, &[1.0, 0.9, 1.0]);
        assert!(plain.nurb.as_ref().unwrap().is_rational());
        // the same span with its homogeneous control points (w x, w y, w z, w) times 1e-200
        let mut tiny = plain.clone();
        for c in tiny.nurb.as_mut().unwrap().cpts_mut() {
            c.x *= 1e-200;
            c.y *= 1e-200;
            if c.z != crate::nurbs::math::NOZ {
                c.z *= 1e-200;
            }
            c.w *= 1e-200;
        }
        assert!(tiny
            .nurb
            .as_ref()
            .unwrap()
            .cpts()
            .iter()
            .all(|c| c.w > 0.0 && c.w < 1e-199));
        let b = span_bounds(tiny.nurb.as_ref().unwrap()).unwrap();
        let p = span_bounds(plain.nurb.as_ref().unwrap()).unwrap();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * a.abs().max(b.abs());
        assert!(
            close(b.speed, p.speed) && close(b.radius, p.radius),
            "{b:?} {p:?}"
        );
        let (mut speed, mut radius) = (f64::INFINITY, f64::INFINITY);
        for i in 0..=2000 {
            let (s, r) = speed_and_radius(&plain, f64::from(i) / 2000.0);
            speed = speed.min(s);
            radius = radius.min(r);
        }
        assert!(
            b.speed.is_finite() && b.speed <= speed * (1.0 + 1e-12),
            "{b:?} {speed}"
        );
        assert!(
            b.radius.is_finite() && b.radius <= radius * (1.0 + 1e-12),
            "{b:?} {radius}"
        );
    }

    

    /// WR-560 (fork tangency-labs/smlib 54ca3e0, #1524): the trim of a r 0.003 hole on a
    /// plane spanning 4500 x 4500 has control points 6.7e-7 apart in (u, v), under the
    /// pole tolerance `SM_ZONE_TOL_3D / 10`; on the plane they are 0.003 apart.
    #[test]
    fn issue_1524_uv_trim_control_points_are_measured_on_its_surface() {
        let k = Kernel::default();
        let (trim, plane) = circle_trim_on_plane((2250.0, 2250.0, 0.003), (4500.0, 4500.0));
        let idx = failed_tests(&k, &trim, Some(&plane));
        assert!(!idx.contains(&15), "{idx:?}");
    }

    /// [`radius_clears_on_surface`] bounds the radius of the trim's image: on a plane
    /// spanning 600 x 3 over the unit square, the quadratic trim whose image has the
    /// control points `(-1, 1) (0, -1) (1, 1)` about the square's centre (a parabola 200
    /// times as narrow in (u, v) as on the plane) has its least radius, `a^2 / 2b = 0.5`,
    /// at its apex. It clears 0.25 over the whole trim and does not clear 1.
    #[test]
    fn a_trim_on_a_plane_clears_the_radius_of_its_image() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let k = Kernel::default();
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(600.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(600.0, 3.0, 0.0),
            )
            .unwrap(),
        );
        let at = |x: f64, y: f64| [0.5 + x / 600.0, 0.5 + y / 3.0];
        let trim = uv_bezier(&[at(-1.0, 1.0), at(0.0, -1.0), at(1.0, 1.0)]);
        assert!(radius_clears_on_surface(&k, &trim, &plane, 0.0, 1.0, 0.25).unwrap());
        assert!(!radius_clears_on_surface(&k, &trim, &plane, 0.0, 1.0, 1.0).unwrap());
    }

    /// A r 6 sphere about the origin, its poles on z, and its natural UV domain.
    fn sphere() -> (Surface, Extent2d) {
        use crate::surface::sphere::{Sphere, SphereOptions};
        let k = Kernel::default();
        let mut sphere = Sphere::new(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
            6.0,
            SphereOptions::default(),
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let surface = Surface::from(sphere);
        let dom = surface.natural_uv_domain_if_built();
        (surface, dom)
    }

    /// A 2D trim of `degree` through the control points `pts` (one Bezier piece).
    fn uv_bezier(pts: &[[f64; 2]]) -> BSplineCurve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let control: Vec<Vec3> = pts.iter().map(|p| Vec3::new(p[0], p[1], 0.0)).collect();
        let m = control.len();
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: m - 1,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[m, m],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap()
    }

    /// Near a pole: a straight trim along u at fixed v on a r 6 sphere is an arc of a
    /// circle of latitude, whose radius is its distance from the sphere's axis (about 2e-5
    /// 1e-6 of the way from either pole, 6 halfway up). The bound clears half that radius
    /// over the whole trim and does not clear twice it.
    #[test]
    fn a_trim_near_a_sphere_pole_clears_the_radius_of_its_image() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        for f in [1e-6, 0.5, 1.0 - 1e-6] {
            let v = dom.min().y + f * h;
            let (u0, u1) = (dom.min().x + 0.1 * w, dom.min().x + 0.7 * w);
            let trim = uv_bezier(&[[u0, v], [u1, v]]);
            let p = surface
                .evaluate_point(&k, Point2::new(0.5 * (u0 + u1), v))
                .unwrap();
            let radius = (p.x * p.x + p.y * p.y).sqrt();
            let clears = |tol| radius_clears_on_surface(&k, &trim, &surface, 0.0, 1.0, tol);
            assert!(clears(0.5 * radius).unwrap(), "f {f}: {radius}");
            assert!(!clears(2.0 * radius).unwrap(), "f {f}: {radius}");
        }
    }

    /// A trim on the boundary of the sphere's domain: a cubic run 3 % of the way down a
    /// meridian from either pole (v from an end of its range), at mid longitude and on
    /// either side of the seam, and one along the seam on either side of the domain, clear
    /// of the poles. Each image is an arc of a great circle of the r 6 ball, so the bound
    /// clears the radius 3 and does not clear 12.
    ///
    /// The top of each range is the knot 1. A piece's range, taken from its power
    /// coefficients alone, passed that knot by the rounding of the trim's evaluation in
    /// intervals (1.0000000000000235 for the piece 0 to 0.25 of the trim from the top pole
    /// at mid longitude, against the 1.0000000000000142 the knot range's slack allows), at
    /// every halving: no
    /// piece that touched the top of a range was enclosed, and the trims that end on the top
    /// pole or lie on the seam's top side did not clear any radius. The range of the span's
    /// control points, which is exact, holds the piece too.
    #[test]
    fn a_trim_on_the_boundary_of_a_sphere_s_domain_clears_the_radius_of_its_image() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        let (top, bottom) = (dom.max().y, dom.min().y);
        let meridian = |u: f64, from: f64, to: f64| {
            let at = |f: f64| [u, from + f * (to - from)];
            uv_bezier(&[at(0.0), at(1.0 / 3.0), at(2.0 / 3.0), at(1.0)])
        };
        let mut trims = Vec::new();
        for u in [dom.min().x, dom.min().x + 0.7 * w, dom.max().x] {
            trims.push((
                meridian(u, top, top - 0.03 * h),
                format!("from the top pole at u {u}"),
            ));
            trims.push((
                meridian(u, bottom, bottom + 0.03 * h),
                format!("from the bottom pole at u {u}"),
            ));
        }
        for u in [dom.min().x, dom.max().x] {
            trims.push((
                meridian(u, bottom + 0.2 * h, bottom + 0.7 * h),
                format!("along the seam at u {u}"),
            ));
        }
        for (trim, what) in &trims {
            let clears = |tol| radius_clears_on_surface(&k, trim, &surface, 0.0, 1.0, tol);
            assert!(clears(3.0).unwrap(), "{what}");
            assert!(!clears(12.0).unwrap(), "{what}");
        }
    }

    /// A trim that runs into a sphere's pole off the meridian it ends on, as the trace's
    /// trim does where its end is moved onto a pole beside the seam: the straight trim from
    /// the corner of the domain where the seam's top side meets the top pole, `(u, v)` =
    /// `(u_max - a s, v_max - b s)`. With the longitude `λ` and the angle from the pole `φ`,
    /// its image `R (sin φ cos λ, sin φ sin λ, cos φ)` arrives at the pole with
    /// `λ = λ0 + α φ + O(φ²)`, where its curvature is `sqrt(1 + 4 α²) / R` (the normal
    /// curvature `1 / R` and the geodesic curvature `2 α / R`: at `φ = 0` the image's first
    /// derivative in `φ` is `R e(λ0)` and its second is `2 R α e'(λ0) - R z`). The sphere's
    /// net is four quarter turns in u and two in v, rational quadratics with the weights
    /// 1, `1/√2`, 1, whose angle runs at `√2` per quarter at their ends: `dλ/du = 4√2 / w`
    /// and `dφ/dv = 2√2 / h` at that corner, so `α = 2 (a / w) / (b / h)`.
    ///
    /// For `α = 1` (a radius of `6/√5`, 2.68) and `α = 600` over a trim 1.7e-4 long (5.0e-3:
    /// the shape of the trim of a ball cut 1e-6 off its pole with its seam turned 0.02 rad),
    /// the bound clears half the radius at the pole over the whole trim and does not clear
    /// twice it. Away from the pole the image bends less: with `x = α sin φ` the geodesic
    /// curvature of `λ = λ0 + α φ` is `α cos φ (2 + x²) / (R (1 + x²)^(3/2))`, which falls
    /// as `φ` grows (ARGUED for the trim here, whose `λ` and `φ` are not linear in `s`; the
    /// test asserts the verdicts). Neither cleared any radius before the control points'
    /// range was taken: the piece at the corner was never enclosed.
    #[test]
    fn a_trim_into_a_sphere_pole_beside_the_seam_clears_the_radius_of_its_image() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        for (alpha, b) in [(1.0, 0.03), (600.0, 1e-5)] {
            let a = 0.5 * alpha * b;
            let at = |s: f64| [dom.max().x - a * w * s, dom.max().y - b * h * s];
            let trim = uv_bezier(&[at(0.0), at(1.0 / 3.0), at(2.0 / 3.0), at(1.0)]);
            let radius = 6.0 / (1.0 + 4.0 * alpha * alpha).sqrt();
            let clears = |tol| radius_clears_on_surface(&k, &trim, &surface, 0.0, 1.0, tol);
            assert!(clears(0.5 * radius).unwrap(), "α {alpha}: {radius}");
            assert!(!clears(2.0 * radius).unwrap(), "α {alpha}: {radius}");
        }
    }

    /// The sliver certificate on the boundary of the sphere's domain. A cubic with a
    /// zero-speed start (`P0 = P1`) on a pole or on the seam, running 2 % of the way along
    /// its meridian: its first 1e-7 of parameter moves 3e-16 in (u, v), a sliver within
    /// `STRETCH_SLIVER_ULPS ε |P|_max`, and its first 1e-3 moves 3e-8, which is not one.
    /// The verdicts are the same on the bottom pole, off the boundary, on the top pole and
    /// on the seam's top side. The last two (v or u at the knot 1) were never certified:
    /// the sliver's range passed that knot by the rounding of its coefficients, and no
    /// Jacobian was enclosed.
    #[test]
    fn a_sliver_on_the_boundary_of_a_sphere_s_domain_is_certified() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        let (mid, top, bottom) = (dom.min().x + 0.7 * w, dom.max().y, dom.min().y);
        for (what, u, v, dv) in [
            ("on the bottom pole", mid, bottom, 0.01 * h),
            ("off the boundary", mid, bottom + 0.6 * h, 0.01 * h),
            ("on the top pole", mid, top, -0.01 * h),
            (
                "on the top pole beside the seam",
                dom.max().x,
                top,
                -0.01 * h,
            ),
            (
                "on the seam's top side",
                dom.max().x,
                bottom + 0.6 * h,
                0.01 * h,
            ),
        ] {
            let pts = [[u, v], [u, v], [u, v + dv], [u, v + 2.0 * dv]];
            let trim = uv_bezier(&pts);
            let p_max = pts
                .iter()
                .fold(0.0_f64, |m, p| m.max(det::hypot(p[0], p[1])));
            let length = STRETCH_SLIVER_ULPS * f64::EPSILON * p_max;
            let sliver = |hi| sliver_within(&k, &trim, &surface, 0.0, hi, length);
            assert!(sliver(1e-7).unwrap(), "{what}");
            assert!(!sliver(1e-3).unwrap(), "{what}");
        }
    }

    /// A real cusp near a pole is still reported: a quadratic trim turning sharply in
    /// (u, v), 1.5 % of the way from the sphere's pole, where the surface is regular. Its
    /// turn, `(-e, h) (0, -h) (e, h)` about its apex with `e = 1e-5` and `h = 2e-3` of the
    /// domain, has radius `e^2 / 2h` in (u, v) and one about as small on the ball, far
    /// below test 13's tolerance: the bound does not clear it and test 13 reports.
    #[test]
    fn a_cusp_near_a_sphere_pole_is_reported() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        let (u, v) = (dom.min().x + 0.5 * w, dom.max().y - 0.015 * h);
        let (e, hh) = (1e-5 * w, 2e-3 * h);
        let trim = uv_bezier(&[[u - e, v + hh], [u, v - hh], [u + e, v + hh]]);
        let tol = 1e-4;
        assert!(!radius_clears_on_surface(&k, &trim, &surface, 0.0, 1.0, tol).unwrap());
        let idx = failed_tests(&k, &trim, Some(&surface));
        assert!(idx.contains(&13), "{idx:?}");
    }

    /// The zero-speed stretch certificate: over a stretch taken as the whole of a trim, a
    /// latitude arc halfway up the r 6 ball (radius 6) clears half the growth line of the
    /// tolerance 1e-3 (at each piece's near edge), and the V cusp near the pole of
    /// [`a_cusp_near_a_sphere_pole_is_reported`] does not, from either end. (A unit test
    /// of the certificate: a whole trim with a zero-speed tangent end on a tangent edge,
    /// a corner inside its stretch and a false-alarm turn elsewhere is not built here.)
    #[test]
    fn a_corner_inside_a_zero_speed_stretch_is_not_cleared() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        let v = dom.min().y + 0.5 * h;
        let arc = uv_bezier(&[[dom.min().x + 0.1 * w, v], [dom.min().x + 0.7 * w, v]]);
        let unit = Extent1d::from_raw(0.0, 1.0);
        for end in [0, 1] {
            assert!(stretch_clears_on_surface(&k, &arc, &surface, &unit, end, 1.0, 1e-3).unwrap());
        }
        let (u, v) = (dom.min().x + 0.5 * w, dom.max().y - 0.015 * h);
        let (e, hh) = (1e-5 * w, 2e-3 * h);
        let cusp = uv_bezier(&[[u - e, v + hh], [u, v - hh], [u + e, v + hh]]);
        for end in [0, 1] {
            assert!(
                !stretch_clears_on_surface(&k, &cusp, &surface, &unit, end, 1.0, 1e-3).unwrap()
            );
        }
    }

    /// The zero-speed stretch certificate on a genuine zero-speed end: the cubic with
    /// `P0 = P1` = (0.2, 0.2), (0.6, 0.2), (0.6, 0.6) on the unit plane (isometric, so its
    /// image's radius is its own) has, near the start, a radius on the growth line to first
    /// order (rate `12 |a|^3 / |a x b|` = 4.8, `a = P2 - P0`, `b = P3 - 3 P2 + 2 P0`). Its
    /// WR-668 stretch for the tolerance 1e-3 (2.1e-4) clears down to the rounding-level
    /// sliver (about 2e-7 of the end). So does the reversed cubic's at its far end, on
    /// the domain [0, 1] and on [1000, 1001], a domain end far from 0 (where pieces cut at
    /// `2^-52` of the stretch would round onto the end).
    #[test]
    fn a_genuine_zero_speed_end_clears_its_stretch() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let pts = [[0.2, 0.2], [0.2, 0.2], [0.6, 0.2], [0.6, 0.6]];
        let mut back = pts;
        back.reverse();
        let tol = 1e-3;
        for (cubic, end, lo) in [
            (uv_cubic_on(&pts, 0.0), 0, 0.0),
            (uv_cubic_on(&back, 0.0), 1, 0.0),
            (uv_cubic_on(&back, 1000.0), 1, 1000.0),
        ] {
            let stretch = zero_speed_radius_stretch(&cubic, end, tol)
                .unwrap()
                .unwrap();
            assert!((stretch - tol / 4.8).abs() <= 1e-9 * stretch, "{stretch:e}");
            let domain = Extent1d::from_raw(lo, lo + 1.0);
            assert!(
                stretch_clears_on_surface(&k, &cubic, &plane, &domain, end, stretch, tol).unwrap(),
                "end {end} on [{lo}, {}]",
                lo + 1.0
            );
        }
    }

    /// The sliver at a zero-speed end is one polynomial piece. A cubic trim on the unit
    /// plane (knots 0, 1e-4, 1e-3, 2e-3, 3e-3, 1; single interior knots, so C2) whose
    /// first span (0 to 1e-4) has its control points within two ulps of (0.2, 0.2), so
    /// `|c'|` is 0 and `|c''|` tiny at the start, and which then runs out to (0.6, 0.2) and
    /// turns back there sharply but smoothly inside the span 2e-3 to 3e-3 (asserted: its
    /// radius there does not clear 1e-6; about 8e-9 near t = 3.0e-3 by sampling). A sliver
    /// from the end's derivatives alone would run past 3e-3 (asserted) and cover the
    /// turn. The sliver's extent certificate keeps the turn out of the sliver: it certifies
    /// one polynomial piece only, so the sliver ends at the knot 1e-4, the turn is in the
    /// pieces, and the stretch (0.05, taken as given) does not clear. MEASURED by probe:
    /// with the sliver taken uncertified, as at df391d2ef, the stretch clears and this test
    /// fails. The turn's radius is bounded above at one point in rounded intervals.
    #[test]
    fn a_turn_past_a_collapsed_end_span_is_not_cleared() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let a1 = f64::from_bits(0.2_f64.to_bits() + 1);
        let a2 = f64::from_bits(0.2_f64.to_bits() + 2);
        let trim = curve(
            3,
            &[
                [0.2, 0.2, 0.0],
                [0.2, 0.2, 0.0],
                [a1, 0.2, 0.0],
                [a2, 0.2, 0.0],
                [0.6, 0.2, 0.0],
                [0.6, 0.201, 0.0],
                [0.2, 0.202, 0.0],
                [0.2, 0.6, 0.0],
            ],
            &[
                0.0, 0.0, 0.0, 0.0, 1e-4, 1e-3, 2e-3, 3e-3, 1.0, 1.0, 1.0, 1.0,
            ],
        );
        assert!(!radius_clears_on_surface(&k, &trim, &plane, 2e-3, 3e-3, 1e-6).unwrap());
        // the radius at t0 = 2.9971e-3 (span 2e-3 to 3e-3), bounded above: |c'|^3 / |c' x c''|
        {
            use crate::blend::fillet_section::certificate::{curve_derivs_over, NurbsCurve};
            use crate::blend::fillet_section::interval::Ivl;
            let nc = NurbsCurve::of(&trim).unwrap();
            let d = curve_derivs_over(&nc, Ivl::from(2.9971e-3), 2, Some(6)).unwrap();
            let (d1, d2) = (d[1], d[2]);
            let speed_sq = d1.x * d1.x + d1.y * d1.y;
            let cross = d1.x * d2.y - d1.y * d2.x;
            assert!(cross.lo > 0.0 || cross.hi < 0.0);
            let cross_lo = Ivl::from(cross.lo.abs().min(cross.hi.abs()));
            let radius_hi = (speed_sq * speed_sq.sqrt() / cross_lo).hi;
            assert!(radius_hi <= 1e-6, "{radius_hi:e}");
        }
        let d = trim.evaluate(0.0, 2, true, false).unwrap();
        let (speed, accel) = (d[1].length(), d[2].length());
        assert!(speed == 0.0 && accel > 0.0, "{speed:e} {accel:e}");
        let p_max = (0.6_f64 * 0.6 + 0.201 * 0.201).sqrt();
        let quarter = 0.25 * STRETCH_SLIVER_ULPS * f64::EPSILON * p_max;
        let uncapped = (2.0 * quarter / accel).sqrt();
        assert!(uncapped > 3e-3, "{uncapped:e}");
        let unit = Extent1d::from_raw(0.0, 1.0);
        assert!(!stretch_clears_on_surface(&k, &trim, &plane, &unit, 0, 0.05, 1e-3).unwrap());
    }

    /// A C0 corner at a knot of full multiplicity is never cleared: a quadratic trim on the
    /// r 6 ball halfway up, along the latitude circle and then down a meridian, with the
    /// double knot 0.5 at the corner. The radius bound cuts its pieces at the knots, so it
    /// would see two smooth arcs (MEASURED: without the knot check it clears 1e-3); the knot,
    /// whose two tangents are not certified parallel, refuses it. Test 7 reports the trim;
    /// test 13 finds no solution at such a knot (also on main, MEASURED), so the pass-over
    /// had nothing to hide here, and the knot check keeps it so where test 13 does find one.
    /// The same trim with its double knot on a straight run (a G1 join, the tangents
    /// parallel) is not refused for the knot: the radius bound decides it.
    #[test]
    fn a_c0_corner_at_a_knot_is_not_cleared() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let trim = uv_quadratic(
            &[
                lon_lat(&dom, 1.0, 0.3),
                lon_lat(&dom, 1.2, 0.3),
                lon_lat(&dom, 1.4, 0.3),
                lon_lat(&dom, 1.4, 0.1),
                lon_lat(&dom, 1.4, -0.1),
            ],
            &[0.0, 0.5, 1.0],
            &[3, 2, 3],
        );
        assert!(!radius_clears_on_surface(&k, &trim, &surface, 0.0, 1.0, 1e-3).unwrap());
        let idx = failed_tests(&k, &trim, Some(&surface));
        assert!(idx.contains(&7), "{idx:?}");
        // a G1 join: the double knot in the middle of a straight run along the circle
        let join = uv_quadratic(
            &[
                lon_lat(&dom, 1.0, 0.3),
                lon_lat(&dom, 1.1, 0.3),
                lon_lat(&dom, 1.2, 0.3),
                lon_lat(&dom, 1.3, 0.3),
                lon_lat(&dom, 1.4, 0.3),
            ],
            &[0.0, 0.5, 1.0],
            &[3, 2, 3],
        );
        assert!(radius_clears_on_surface(&k, &join, &surface, 0.0, 1.0, 1e-3).unwrap());
        // a near-G1 corner, 1e-8 rad, at a double knot on a straight run of the unit plane:
        // still a corner
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let bend: f64 = 1e-8;
        let kinked = uv_quadratic(
            &[
                [0.2, 0.2],
                [0.3, 0.2],
                [0.4, 0.2],
                [0.4 + 0.1 * det::cos(bend), 0.2 + 0.1 * det::sin(bend)],
                [0.4 + 0.2 * det::cos(bend), 0.2 + 0.2 * det::sin(bend)],
            ],
            &[0.0, 0.5, 1.0],
            &[3, 2, 3],
        );
        assert!(!radius_clears_on_surface(&k, &kinked, &plane, 0.0, 1.0, 1e-3).unwrap());
        let straight = uv_quadratic(
            &[[0.2, 0.2], [0.3, 0.2], [0.4, 0.2], [0.5, 0.2], [0.6, 0.2]],
            &[0.0, 0.5, 1.0],
            &[3, 2, 3],
        );
        assert!(radius_clears_on_surface(&k, &straight, &plane, 0.0, 1.0, 1e-3).unwrap());
        // a knot of multiplicity 3 on a quadratic (the curve may jump there): refused
        // (the raw NURB: the canonical constructor would reduce the knot)
        let jump = curve(
            2,
            &[
                [0.2, 0.2, 0.0],
                [0.3, 0.2, 0.0],
                [0.4, 0.2, 0.0],
                [0.4, 0.2, 0.0],
                [0.5, 0.2, 0.0],
                [0.6, 0.2, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0],
        );
        assert!(!radius_clears_on_surface(&k, &jump, &plane, 0.0, 1.0, 1e-3).unwrap());
    }

    /// A G1 join whose control points are rounded keeps the pass-over: the straight run
    /// `(0.7, 0.4) + i h (cos a, sin a)`, `i = 0..4`, `h = 1e-4`, on the unit plane as two
    /// quadratic pieces joined at a double knot, each control point rounded on its own, so
    /// that the knot's two legs are parallel only to the points' rounding (up to
    /// `ulp(0.7) / h`, about 1e-12 rad). MEASURED by probe: the cross product's enclosure at
    /// the knot reaches 1.3e-10 to 1.9e-10 of `|a| |b|` for the five directions, beyond
    /// `64 ε` (1.4e-14), so a rule of `64 ε` alone would refuse every one of these
    /// straight runs; the enclosures' widths term admits them (allowance 3.8e-10). The
    /// near-G1 corner of 1e-8 rad in [`a_c0_corner_at_a_knot_is_not_cleared`] is still
    /// refused.
    #[test]
    fn a_straight_run_with_rounded_control_points_clears() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let h = 1e-4;
        for a in [0.3f64, 0.7, 1.1, 2.0, 2.9] {
            let (sn, cs) = det::sin_cos(a);
            let at = |i: f64| [0.7 + i * h * cs, 0.4 + i * h * sn];
            let run = uv_quadratic(
                &[at(0.0), at(1.0), at(2.0), at(3.0), at(4.0)],
                &[0.0, 0.5, 1.0],
                &[3, 2, 3],
            );
            assert!(
                radius_clears_on_surface(&k, &run, &plane, 0.0, 1.0, 1e-3).unwrap(),
                "{a}"
            );
        }
    }

    /// The half-line definition reports a real defect: the positive cubic of
    /// [`a_genuine_zero_speed_end_clears_its_stretch`] read against a growth line 2.5 times
    /// as steep as its own (the stretch taken as 0.4 times its WR-668 stretch), so that its
    /// radius is 0.4 times the line, below the half the definition asks, does not clear;
    /// against its own line it does.
    #[test]
    fn a_radius_below_half_the_growth_line_is_reported() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let cubic = uv_cubic_on(&[[0.2, 0.2], [0.2, 0.2], [0.6, 0.2], [0.6, 0.6]], 0.0);
        let tol = 1e-3;
        let stretch = zero_speed_radius_stretch(&cubic, 0, tol).unwrap().unwrap();
        let unit = Extent1d::from_raw(0.0, 1.0);
        assert!(stretch_clears_on_surface(&k, &cubic, &plane, &unit, 0, stretch, tol).unwrap());
        assert!(
            !stretch_clears_on_surface(&k, &cubic, &plane, &unit, 0, 0.4 * stretch, tol).unwrap()
        );
    }

    /// The cap is what lets a stretch whose first knot lies inside the uncapped sliver be
    /// certified: the cubic of [`a_genuine_zero_speed_end_clears_its_stretch`] with the knot
    /// `a = 0.9` times its sliver length inserted (Boehm: the same curve up to rounding).
    /// With the cap the sliver ends at `a`, inside one span, and the stretch clears. MEASURED
    /// by probe: without the cap the sliver crosses `a`, its extent certificate refuses it,
    /// and the stretch is not certified. The stretch is the plain cubic's: on the knotted
    /// curve WR-668's stretch detection (`zero_speed_radius_stretch`) reads `C'''` off the
    /// 1.8e-7 first span, where rounding swamps it, and finds no stretch, so the production
    /// path never reaches the certificate here (a WR-668 limitation, recorded in the PR).
    #[test]
    fn a_zero_speed_end_with_a_knot_inside_its_sliver_clears() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let pts = [[0.2, 0.2], [0.2, 0.2], [0.6, 0.2], [0.6, 0.6]];
        let plain = uv_cubic_on(&pts, 0.0);
        let d = plain.evaluate(0.0, 2, true, false).unwrap();
        let accel = d[2].length();
        let p_max = (0.6_f64 * 0.6 + 0.6 * 0.6).sqrt();
        let quarter = 0.25 * STRETCH_SLIVER_ULPS * f64::EPSILON * p_max;
        let sliver = (2.0 * quarter / accel).sqrt();
        let a = 0.9 * sliver;
        let lerp = |x: [f64; 2], y: [f64; 2]| {
            [
                (1.0 - a) * x[0] + a * y[0],
                (1.0 - a) * x[1] + a * y[1],
                0.0,
            ]
        };
        let trim = curve(
            3,
            &[
                [0.2, 0.2, 0.0],
                lerp(pts[0], pts[1]),
                lerp(pts[1], pts[2]),
                lerp(pts[2], pts[3]),
                [0.6, 0.6, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.0, a, 1.0, 1.0, 1.0, 1.0],
        );
        let tol = 1e-3;
        // the plain cubic's stretch (its third derivative, read off the short first span of
        // the knotted one, is lost to rounding)
        let stretch = zero_speed_radius_stretch(&plain, 0, tol).unwrap().unwrap();
        let unit = Extent1d::from_raw(0.0, 1.0);
        assert!(stretch_clears_on_surface(&k, &trim, &plane, &unit, 0, stretch, tol).unwrap());
    }

    /// Where `ulp(t_end)` binds the sliver, the sliver's extent is not at the trim's
    /// rounding and the stretch is not certified: the cubic of
    /// [`a_genuine_zero_speed_end_clears_its_stretch`] on [2^33, 2^33 + 1], where
    /// `ulp(2^33)` = 1.9e-6 is far above the 2e-7 sliver of the domain [0, 1], moves about
    /// `|c''| ulp² / 2` = 4.3e-12 within it, above `L` = 1.9e-13.
    #[test]
    fn a_stretch_whose_sliver_the_ulp_binds_is_not_cleared() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        let lo = det::powi(2f64, 33);
        let cubic = uv_cubic_on(&[[0.2, 0.2], [0.2, 0.2], [0.6, 0.2], [0.6, 0.6]], lo);
        let tol = 1e-3;
        let stretch = tol / 4.8;
        let domain = Extent1d::from_raw(lo, lo + 1.0);
        assert!(!stretch_clears_on_surface(&k, &cubic, &plane, &domain, 0, stretch, tol).unwrap());
    }

    /// A cubic 2D trim through the control points `pts` on the domain `[lo, lo + 1]`.
    fn uv_cubic_on(pts: &[[f64; 2]; 4], lo: f64) -> BSplineCurve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let control: Vec<Vec3> = pts.iter().map(|p| Vec3::new(p[0], p[1], 0.0)).collect();
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 3,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 4],
            knots: &[lo, lo + 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap()
    }

    /// A quadratic 2D trim through the control points `pts` with the distinct `knots` and
    /// their multiplicities `mults` (ends 3, interior 1).
    fn uv_quadratic(pts: &[[f64; 2]], knots: &[f64], mults: &[usize]) -> BSplineCurve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let control: Vec<Vec3> = pts.iter().map(|p| Vec3::new(p[0], p[1], 0.0)).collect();
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 2,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: mults,
            knots,
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap()
    }

    /// The (u, v) of longitude `lon` and latitude `lat` (radians) on [`sphere`]'s domain.
    fn lon_lat(dom: &Extent2d, lon: f64, lat: f64) -> [f64; 2] {
        let (w, h) = (dom.max().x - dom.min().x, dom.max().y - dom.min().y);
        [
            dom.min().x + lon / (2.0 * PI) * w,
            dom.min().y + (lat + 0.5 * PI) / PI * h,
        ]
    }

    /// A trim that comes down a meridian of the r 6 sphere from the equator to 0.01 rad from
    /// the pole and turns there onto the circle of latitude, sweeping 2 rad of longitude (the
    /// control points (lon, lat) `(0, 0) (0, π/2 - 0.05) (0, π/2 - 0.01) (2, π/2 - 0.01)`,
    /// knots 0, 0.9, 1), followed by the control points `extra` (with two of them, knots 0,
    /// 0.9, 0.95, 0.97, 1). Its middle lies on the meridian at a latitude of about 70°, where
    /// a step in u is about 33 times as long as at the turn. So the turn onto the latitude
    /// circle, whose u leg is 2 rad but 0.12 long on the ball, mapped by the metric at the
    /// middle (WR-560), gives test-13 solutions of 3.4e-4 to 7.4e-4 against the tolerance
    /// 1.0e-3 (measured), while its image on the ball has a least radius of about 6.8e-3 (a
    /// closed-form model of the curve, sampled; the test asserts only the verdicts).
    fn turn_onto_a_latitude_circle(dom: &Extent2d, extra: &[[f64; 2]]) -> BSplineCurve {
        let top = 0.5 * PI - 0.01;
        let mut pts = vec![
            lon_lat(dom, 0.0, 0.0),
            lon_lat(dom, 0.0, top - 0.04),
            lon_lat(dom, 0.0, top),
            lon_lat(dom, 2.0, top),
        ];
        pts.extend(extra.iter().map(|&[lon, lat]| lon_lat(dom, lon, lat)));
        if extra.is_empty() {
            uv_quadratic(&pts, &[0.0, 0.9, 1.0], &[3, 1, 3])
        } else {
            uv_quadratic(&pts, &[0.0, 0.9, 0.95, 0.97, 1.0], &[3, 1, 1, 1, 3])
        }
    }

    /// The trim of [`turn_onto_a_latitude_circle`]: the turn that is sharp only in the
    /// mapped (u, v) is passed over, so test 13 does not report. Without the pass-over (on
    /// main) test 13 reports this trim.
    #[test]
    fn a_turn_near_a_sphere_pole_that_is_smooth_on_the_ball_is_passed_over() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let trim = turn_onto_a_latitude_circle(&dom, &[]);
        let idx = failed_tests(&k, &trim, Some(&surface));
        assert!(!idx.contains(&13), "{idx:?}");
    }

    /// The same turn, followed along the latitude circle by a corner that is sharp on the
    /// ball: the control points `(2.06, π/2 - 0.01) (2.06, π/2 - 0.31)` and knots 0, 0.9,
    /// 0.95, 0.97, 1 turn back down a meridian over 0.06 rad of longitude, 0.0036 long on
    /// the ball. On the ball the corner's radius is about 5e-6 at t = 0.97; the turn at
    /// t = 0.9 still has a radius of about 3.1e-3 there at its own parameter, which a test
    /// at one point passes. Over `[0.9, 0.95]` the bound clears the tolerance 1e-3; over
    /// `[0.9, 1]`, which holds the corner off the turn's parameter, it does not.
    ///
    /// Test 13 reports the trim. Mapped, the corner reads about 4.2e-3, above the tolerance,
    /// so the analysis finds no solution there; a pass-over certified only out to the
    /// neighbouring solutions passed the turn at 0.9 and so the whole trim. The pass-over is
    /// certified over the whole trim, which the corner fails, so the turn is reported.
    #[test]
    fn a_kink_on_the_ball_off_a_turns_parameter_is_not_cleared() {
        let k = Kernel::default();
        let (surface, dom) = sphere();
        let top = 0.5 * PI - 0.01;
        let trim = turn_onto_a_latitude_circle(&dom, &[[2.06, top], [2.06, top - 0.3]]);
        let clears = |lo, hi| radius_clears_on_surface(&k, &trim, &surface, lo, hi, 1e-3);
        assert!(clears(0.9, 0.95).unwrap());
        assert!(!clears(0.9, 1.0).unwrap());
        let idx = failed_tests(&k, &trim, Some(&surface));
        assert!(idx.contains(&13), "{idx:?}");
    }

    /// WR-668 (fork tangency-labs/smlib ecf1963): `C(t) = (t^2, t^3, 0)` on `[0, 1]`,
    /// `y = x^(3/2)`, the shape of the curve where two surfaces touch at a vertex (a
    /// G2 blend's tangent end): curvature growing as `s^(-1/2)` in the length `s`,
    /// zero speed at `t = 0`, radius of curvature `t (4 + 9 t^2)^(3/2) / 6`, growing as
    /// `4/3 t`. The Bezier `(0,0) (0,0) (1/3,0) (1,1)` with the knot `a = 5e-5`
    /// inserted (Boehm: `Q_i = (1 - a) P_(i-1) + a P_i`), as an interpolated rib has
    /// knots close to its end: the radius minimum the check's analysis finds is at
    /// that knot, `r(a) ~ 6.7e-5`, below the tolerance `|box| / 10000 = 1.4e-4`.
    fn zero_speed_end_curve() -> BSplineCurve {
        let a = 5e-5;
        let p = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0 / 3.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
        ];
        let lerp = |x: [f64; 3], y: [f64; 3]| {
            [
                (1.0 - a) * x[0] + a * y[0],
                (1.0 - a) * x[1] + a * y[1],
                0.0,
            ]
        };
        curve(
            3,
            &[
                p[0],
                lerp(p[0], p[1]),
                lerp(p[1], p[2]),
                lerp(p[2], p[3]),
                p[3],
            ],
            &[0.0, 0.0, 0.0, 0.0, a, 1.0, 1.0, 1.0, 1.0],
        )
    }

    /// Both ends of an edge over `interval` with its faces tangent there or not.
    fn ends(interval: (f64, f64), faces_tangent: bool) -> EdgeEnds {
        EdgeEnds {
            interval: Extent1d::from_raw(interval.0, interval.1),
            faces_tangent: [Ok(faces_tangent), Ok(faces_tangent)],
            bounds_plane: false,
        }
    }

    /// The tests [`BSplineCurve::assert_valid_on_edge`] reports for `c` on `edge`.
    fn edge_failed_tests(k: &Kernel, c: &BSplineCurve, edge: Option<&EdgeEnds>) -> Vec<u64> {
        let mut list = AssertArray::new();
        let ok = c
            .assert_valid_on_edge(k, Some(&mut list), true, ObjectKey(7), None, edge)
            .unwrap();
        let idx: Vec<u64> = (0..list.len())
            .filter_map(|i| list.get(i).map(|r| r.test_index))
            .collect();
        assert_eq!(ok, idx.is_empty(), "{idx:?}");
        idx
    }

    #[test]
    fn wr_668_zero_speed_tangent_end_is_no_kink() {
        let c = zero_speed_end_curve();
        let tangent = ends((0.0, 1.0), true);
        let k = Kernel::default();
        // at a vertex where the edge's faces touch, the coincident first control points
        // (test 3) and, with the minimum radius read, the radius below the tolerance
        // (test 14) are the zero-speed end (upstream reports both)
        assert!(edge_failed_tests(&k, &c, Some(&tangent)).is_empty());
        assert!(edge_failed_tests(&k, &c, Some(&tangent)).is_empty());
        // on no edge, where the faces meet at an angle, or at no end of the edge, it
        // still fails both. Before tangency-labs/solidcore#2574 the 0 test 14 compared
        // came from the objective failing at the zero-speed end; it is now the radius
        // where the search stopped, still below the tolerance (#2669).
        assert_eq!(edge_failed_tests(&k, &c, None), vec![3, 14]);
        let angled = ends((0.0, 1.0), false);
        assert_eq!(edge_failed_tests(&k, &c, Some(&angled)), vec![3, 14]);
        let inner = ends((0.25, 1.0), true);
        assert_eq!(edge_failed_tests(&k, &c, Some(&inner)), vec![3, 14]);
        // an unported face evaluation is passed on when the end is consulted
        let unported = EdgeEnds {
            interval: Extent1d::from_raw(0.0, 1.0),
            faces_tangent: [
                Err(SolidError::Unported {
                    upstream: "SmSurface::EvaluateNormal",
                    unit: "test",
                }),
                Ok(true),
            ],
            bounds_plane: false,
        };
        assert!(c
            .assert_valid_on_edge(&k, None, true, ObjectKey(7), None, Some(&unported))
            .unwrap_err()
            .is_unported());
    }

    #[test]
    fn wr_668_radius_stretch_is_the_growth_rate() {
        // rate 2 |C''|^3 / |C'' x C'''| = 2 * 8 / 12 = 4/3: the stretch is 3/4 tol
        let c = zero_speed_end_curve();
        let tol = 1e-4;
        let s = zero_speed_radius_stretch(&c, 0, tol).unwrap().unwrap();
        assert!((s - tol * 0.75).abs() <= 1e-12 * s, "{s}");
        // the far end is regular: its radius is far above the tolerance there
        assert_eq!(zero_speed_radius_stretch(&c, 1, tol).unwrap(), None);
        let tangent = ends((0.0, 1.0), true);
        assert!(is_zero_speed_tangent_end(&c, 0, 1e-15, Some(&tangent)).unwrap());
        assert!(!is_zero_speed_tangent_end(&c, 1, 1e-15, Some(&tangent)).unwrap());
    }

    /// The stretch is read in the end's frame (#17744): the Bezier of
    /// [`zero_speed_end_curve`] without its knot, moved to (40, 0, 8), at a tolerance whose
    /// stretch (7.5e-9) leaves `C' x C''` there (3.4e-16) under the rounding `C'` carries
    /// at those coordinates. Read there, the radius at the stretch's far end is off the
    /// tolerance and no stretch is found.
    #[test]
    fn wr_668_radius_stretch_is_read_in_the_end_frame() {
        let tol = 1e-8;
        let at = |x: f64, y: f64| [40.0 + x, y, 8.0];
        let c = curve(
            3,
            &[at(0.0, 0.0), at(0.0, 0.0), at(1.0 / 3.0, 0.0), at(1.0, 1.0)],
            &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        );
        let s = zero_speed_radius_stretch(&c, 0, tol).unwrap().unwrap();
        assert!((s - tol * 0.75).abs() <= 1e-6 * s, "{s}");
    }

    /// [`zero_speed_end_curve`] run backwards, of dimension `dim`: its zero-speed end
    /// is the curve's end (`t = 1`).
    fn zero_speed_at_end_curve(dim: u64) -> BSplineCurve {
        let fwd = zero_speed_end_curve();
        let cur = fwd.nurb.as_ref().unwrap();
        let pts: Vec<[f64; 3]> = cur.cpts().iter().rev().map(|p| [p.x, p.y, p.z]).collect();
        let knots: Vec<f64> = cur.knots().iter().rev().map(|u| 1.0 - u).collect();
        let mut c = curve(3, &pts, &knots);
        c.dim = dim;
        c
    }

    /// A zero-speed tangent end at the curve's end (the fork's `lEnd` 1), as an edge's
    /// 3D curve (test 14) and as a UV trim (test 13): the stretch is measured back from
    /// the domain's max and the radius below the tolerance there is passed over. Test 3
    /// reads only the first pair, and test 4 reports the first pair's values, so with
    /// the minimum radius read only the radius test would fail without WR-668.
    #[test]
    fn wr_668_zero_speed_tangent_end_at_the_curve_end() {
        let tol = 1e-4;
        let tangent = ends((0.0, 1.0), true);
        for (dim, radius_test) in [(3, 14), (2, 13)] {
            let c = zero_speed_at_end_curve(dim);
            let s = zero_speed_radius_stretch(&c, 1, tol).unwrap().unwrap();
            assert!((s - tol * 0.75).abs() <= 1e-9 * s, "{s}");
            assert_eq!(zero_speed_radius_stretch(&c, 0, tol).unwrap(), None);
            assert!(is_zero_speed_tangent_end(&c, 1, 1e-15, Some(&tangent)).unwrap());
            assert!(!is_zero_speed_tangent_end(&c, 0, 1e-15, Some(&tangent)).unwrap());

            let k = Kernel::default();
            assert!(edge_failed_tests(&k, &c, Some(&tangent)).is_empty());
            assert!(edge_failed_tests(&k, &c, Some(&tangent)).is_empty());
            // on no edge, or on an edge that ends past the curve's end, it still fails: its
            // coincident end pair (test 4, as test 3 at a start; SCX catalogue 139) and the
            // radius there
            assert_eq!(edge_failed_tests(&k, &c, None), vec![4, radius_test]);
            let longer = ends((0.0, 1.25), true);
            assert_eq!(
                edge_failed_tests(&k, &c, Some(&longer)),
                vec![4, radius_test]
            );
        }
    }

    /// Coincident end control points that are no zero-speed end stay a fault at a vertex
    /// where the edge's faces touch: the quartic Bezier `(0,0) (0,0)
    /// (0,0) (1,0) (1,1)` has its second derivative vanish at `t = 0` as well
    /// (`sm_IsZeroSpeedTangentEnd` refuses `|C''| <= dScaledZero`), so tests 3 and 14
    /// report the fault.
    #[test]
    fn wr_668_coincident_points_without_curvature_stay_a_fault() {
        let c = curve(
            4,
            &[
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        );
        let tangent = ends((0.0, 1.0), true);
        assert!(!is_zero_speed_tangent_end(&c, 0, EFF_ZERO, Some(&tangent)).unwrap());
        let k = Kernel::default();
        let on_edge = edge_failed_tests(&k, &c, Some(&tangent));
        assert!(on_edge.contains(&3), "{on_edge:?}");
        assert_eq!(edge_failed_tests(&k, &c, None), on_edge);
        // nor on a planar face's boundary
        let planar = EdgeEnds {
            bounds_plane: true,
            ..ends((0.0, 1.0), false)
        };
        assert!(!is_zero_speed_tangent_end(&c, 0, EFF_ZERO, Some(&planar)).unwrap());
        assert_eq!(edge_failed_tests(&k, &c, Some(&planar)), on_edge);
    }

    /// SCX catalogue 139: the WR-668 fault curve reversed, `(1,1) (1,0) (0,0) (0,0) (0,0)`,
    /// has its coincident control points (and vanishing second derivative) at its end, and
    /// fails test 4 there as the forward curve fails test 3 at its start; it passed with no
    /// failed test. A zero-speed tangent end at the end still passes, as at the start.
    #[test]
    fn coincident_end_control_points_fail_at_the_end_as_at_the_start() {
        let k = Kernel::default();
        let kn = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let mut pts = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
        ];
        assert!(edge_failed_tests(&k, &curve(4, &pts, &kn), None).contains(&3));
        pts.reverse();
        let failed = edge_failed_tests(&k, &curve(4, &pts, &kn), None);
        assert!(failed.contains(&4), "{failed:?}");

        let a = 5e-5;
        let p = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [1.0 / 3.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
        ];
        let lerp = |x: [f64; 3], y: [f64; 3]| {
            [
                (1.0 - a) * x[0] + a * y[0],
                (1.0 - a) * x[1] + a * y[1],
                0.0,
            ]
        };
        let mut z = [
            p[0],
            lerp(p[0], p[1]),
            lerp(p[1], p[2]),
            lerp(p[2], p[3]),
            p[3],
        ];
        z.reverse();
        let reversed = curve(3, &z, &[0.0, 0.0, 0.0, 0.0, 1.0 - a, 1.0, 1.0, 1.0, 1.0]);
        let tangent = ends((0.0, 1.0), true);
        assert_eq!(
            edge_failed_tests(&k, &reversed, Some(&tangent)),
            Vec::<u64>::new()
        );
    }

    /// tangency-labs/solidcraft#26442: a zero-speed end at a vertex of an edge bounding a
    /// planar face is no kink whatever the angle between the edge's faces (a letter's
    /// outline whose cubics have the handle on a shared point collapsed, extruded: the
    /// cap and the wall meet square). [`zero_speed_end_curve`] and its reverse, as a 3D
    /// curve (test 14) and a UV trim (test 13): tests 3 and 14 at its start pass, and
    /// the radius test at its end. At no end of the edge, or on an edge bounding no
    /// plane with its faces at an angle, they still fail, as
    /// `wr_668_zero_speed_tangent_end_is_no_kink` has it.
    #[test]
    fn a_translated_collapsed_glyph_handle_clears_its_stretch() {
        let k = Kernel::default();
        for z in [0.0, 3.0] {
            let c = curve(
                3,
                &[
                    [0.0, 0.0, z],
                    [6.0, 0.0, z],
                    [10.0, 10.0, z],
                    [10.0, 10.0, z],
                ],
                &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            );
            let tol = 1e-4;
            let len = zero_speed_radius_stretch(&c, 1, tol).unwrap().unwrap();
            assert!(stretch_clears(&k, &c, None, &c.natural_interval(), 1, len, tol).unwrap());
        }
    }

    #[test]
    fn a_planar_boundary_reports_a_turn_inside_its_zero_speed_stretch() {
        // Power coefficients (t², t³ - 2500t⁴ + 1995t⁵, 0), converted
        // to degree-five Bernstein coefficients using binomial ratios.
        let c = curve(
            5,
            &[
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.3, 0.1, 0.0],
                [0.6, -499.6, 0.0],
                [1.0, -504.0, 0.0],
            ],
            &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        );
        let planar = EdgeEnds {
            bounds_plane: true,
            ..ends((0.0, 1.0), false)
        };
        let failures = edge_failed_tests(&Kernel::default(), &c, Some(&planar));
        assert!(failures.contains(&14), "{failures:?}");
    }

    #[test]
    fn a_surface_trim_reports_a_turn_inside_its_zero_speed_stretch() {
        let k = Kernel::default();
        let plane = Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap(),
        );
        // The plane is isometric: the image is exactly (t², t³-2500t⁴+1995t⁵).
        let sharp = uv_bezier(&[
            [0.0, 0.0],
            [0.0, 0.0],
            [0.1, 0.0],
            [0.3, 0.1],
            [0.6, -499.6],
            [1.0, -504.0],
        ]);
        let planar = EdgeEnds {
            bounds_plane: true,
            ..ends((0.0, 1.0), false)
        };
        let failures = |trim: &BSplineCurve| {
            let mut list = AssertArray::new();
            trim.assert_valid_on_edge(
                &k,
                Some(&mut list),
                true,
                ObjectKey(7),
                Some(&plane),
                Some(&planar),
            )
            .unwrap();
            (0..list.len())
                .filter_map(|i| list.get(i).map(|r| r.test_index))
                .collect::<Vec<_>>()
        };
        let bad = failures(&sharp);
        assert!(bad.contains(&13), "{bad:?}");
        // Genuine collapsed cubic: its vanishing endpoint radius is legitimate.
        let trim = uv_bezier(&[[0.0, 0.0], [0.0, 0.0], [1.0 / 3.0, 0.0], [1.0, 1.0]]);
        let good = failures(&trim);
        assert!(good.is_empty(), "{good:?}");
    }

    #[test]
    fn a_zero_speed_end_bounding_a_plane_is_no_kink() {
        let k = Kernel::default();
        let planar = EdgeEnds {
            bounds_plane: true,
            ..ends((0.0, 1.0), false)
        };
        let c = zero_speed_end_curve();
        assert!(is_zero_speed_tangent_end(&c, 0, 1e-15, Some(&planar)).unwrap());
        assert!(!is_zero_speed_tangent_end(&c, 1, 1e-15, Some(&planar)).unwrap());
        assert!(edge_failed_tests(&k, &c, Some(&planar)).is_empty());
        let inner = EdgeEnds {
            bounds_plane: true,
            ..ends((0.25, 1.0), false)
        };
        assert_eq!(edge_failed_tests(&k, &c, Some(&inner)), vec![3, 14]);
        assert_eq!(
            edge_failed_tests(&k, &c, Some(&ends((0.0, 1.0), false))),
            vec![3, 14]
        );
        for (dim, radius_test) in [(3, 14), (2, 13)] {
            let c = zero_speed_at_end_curve(dim);
            assert!(is_zero_speed_tangent_end(&c, 1, 1e-15, Some(&planar)).unwrap());
            assert!(edge_failed_tests(&k, &c, Some(&planar)).is_empty());
            let longer = EdgeEnds {
                bounds_plane: true,
                ..ends((0.0, 1.25), false)
            };
            assert_eq!(
                edge_failed_tests(&k, &c, Some(&longer)),
                vec![4, radius_test]
            );
        }
    }

    #[test]
    fn issue_2009_assert_valid_unevaluable_interior_knot_derivs_fail_tests_5_6() {
        // tangency-labs/smlib 8843967 (SmBSplineCurve::AssertValid, tests 5/6, WR-663):
        // two knots 1e-30 apart on a borrowed NURB (not spread by `sm_FixupKnotVector`)
        // count as one double knot in `GetKnots` (tolerance 1e-12), while `sm_BasisDerivs`
        // rejects a span <= 1e-24. Upstream the failed evaluation leaves `Vec3::UNDEF`
        // (`length = sqrt(3) * SM_UNDEF_DOUBLE`), reporting that length as the fault
        // value; as the fork, test 5 (2D) / 6 (3D) fails with value `SM_UNDEF_DOUBLE`.
        let on = Kernel::default();

        let borrowed = |dim: u64, p: usize, pts: &[[f64; 3]], knots: &[f64]| {
            let n = pts.len() - 1;
            let mut cur = allocate_nurb_curve(n, p, knots.len() - 1).unwrap();
            for (d, s) in cur.cpts_mut().iter_mut().zip(pts) {
                *d = CPoint::new(s[0], s[1], s[2], NOW);
            }
            cur.knots_mut().copy_from_slice(knots);
            BSplineCurve::from_nurb(cur, dim, true)
        };

        // Upper interval (`from_left = true`) fails on `[0.0, 1e-30]`.
        let upper_knots = [-1.0, -1.0, -1.0, 0.0, 1e-30, 1.0, 1.0, 1.0];

        // Lower interval (`from_left = false`) fails at the second interior knot:
        // `-1e-12` and `-1e-26` merge into knot 1 (spans ~1.0 and ~1e-12 both evaluate),
        // while `1e-26` x2 forms knot 2 (`|-1e-12 - 1e-26| > 1e-12`) whose lower span
        // `[-1e-26, 1e-26]` has width `2e-26 <= 1e-24`.
        let lower_knots = [
            -1.0, -1.0, -1.0, -1e-12, -1e-26, 1e-26, 1e-26, 1.0, 1.0, 1.0,
        ];

        for (knots, expected_param) in [(&upper_knots[..], 0.0), (&lower_knots[..], 1e-26)] {
            let n_cpts = knots.len() - 3;
            let pts: Vec<[f64; 3]> = (0..n_cpts).map(|i| [i as f64, 0.0, 0.0]).collect();

            for (dim, expected_test) in [(2_u64, 5_u64), (3, 6)] {
                let c = borrowed(dim, 2, &pts, knots);
                let mut list_on = AssertArray::new();
                assert!(!c
                    .assert_valid(&on, Some(&mut list_on), true, ObjectKey(1))
                    .unwrap());
                assert_eq!(list_on.len(), 1, "{list_on:?}");
                let r_on = list_on.get(0).unwrap();
                assert_eq!(r_on.test_index, expected_test);
                assert_eq!(r_on.value, UNDEF_DOUBLE);
                assert_eq!(r_on.owner_param, Point2::new(expected_param, 0.0));
            }
        }
    }

    #[test]
    fn issue_2009_assert_valid_failed_property_analyses_fail_tests_11_to_14() {
        // tangency-labs/smlib 8843967 (SmBSplineCurve::AssertValid, tests 11-14, WR-663):
        // a single-span Bezier of degree `GW_MAX_DEGREE` (32) passes the knot, endpoint
        // and pole checks and sizes from its control polygon, then fails both
        // `GlobalPropertyAnalysis` calls in `sm_CreateBezSegments` (`NL_DEG_ERR`). Upstream
        // both failed analyses are ignored as empty solution sets and the curve passes; as
        // the fork, tests 11 & 13 (2D) or 12 & 14 (3D) fail with value `SM_UNDEF_DOUBLE`.
        let on = Kernel::default();

        let deg = crate::nurbs::nurbs_crv::MAX_DEGREE;
        let mut knots = vec![0.0; deg + 1];
        knots.extend(core::iter::repeat_n(1.0, deg + 1));
        let pts: Vec<[f64; 3]> = (0..=deg).map(|i| [i as f64, 0.0, 0.0]).collect();

        for (dim, expected) in [(2_u64, [11_u64, 13]), (3, [12_u64, 14])] {
            let mut cur = allocate_nurb_curve(deg, deg, knots.len() - 1).unwrap();
            for (d, s) in cur.cpts_mut().iter_mut().zip(&pts) {
                *d = CPoint::new(s[0], s[1], s[2], NOW);
            }
            cur.knots_mut().copy_from_slice(&knots);
            let c = BSplineCurve::from_nurb(cur, dim, true);

            let mut list_on = AssertArray::new();
            assert!(!c
                .assert_valid(&on, Some(&mut list_on), true, ObjectKey(9))
                .unwrap());
            let indices: Vec<u64> = list_on.reports().iter().map(|r| r.test_index).collect();
            assert_eq!(indices, expected, "{list_on:?}");
            for r in list_on.reports() {
                assert_eq!(r.value, UNDEF_DOUBLE, "{r:?}");
                assert!(r.tol3d > 0.0, "{r:?}");
            }
        }
    }

    /// A UV trim's corner is a kink only where its image on the surface turns. The
    /// surface is a plane patch that is only `C0` in u across `u = 1`: the point
    /// `(x(u) + v / 2, v, 0)` with `x = u` up to `u = 1` and `x = 1 + 3 (u - 1)` past it.
    /// The straight line `(1.6 + 0.05 t, 0.2 + 0.5 t, 0)` crosses that knot line at
    /// `t = 2.5`, and its exact trim is two straight pieces from `(7/6, 0.2)` through
    /// `(1, 1.45)` to `(0.9, 1.7)`: a corner of 14 degrees in (u, v), on a straight line.
    /// It was refused by test 7. The same corner moved off the knot line (the trim shifted
    /// 0.3 in u) is a corner of the image too, and is still reported.
    #[test]
    fn a_trims_corner_on_its_surfaces_c0_knot_line_is_a_kink_only_if_its_image_turns() {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let k = Kernel::default();
        let net: Vec<Vec<CPoint>> = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 2.0, 3.0, 4.0]
            .iter()
            .map(|&x| {
                vec![
                    CPoint::new(x, 0.0, 0.0, NOW),
                    CPoint::new(x + 1.0, 2.0, 0.0, NOW),
                ]
            })
            .collect();
        let u = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0];
        let v = [0.0, 0.0, 2.0, 2.0];
        let surface =
            Surface::from(BSplineSurface::from_data(6, 1, 3, 1, 10, 3, &net, &u, &v).unwrap());
        let trim = |shift: f64| {
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 2,
                degree: 1,
                control_points: &[
                    Vec3::new(7.0 / 6.0 + shift, 0.2, 0.0),
                    Vec3::new(1.0 + shift, 1.45, 0.0),
                    Vec3::new(0.9 + shift, 1.7, 0.0),
                ],
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[2, 1, 2],
                knots: &[0.0, 2.5, 3.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap()
        };

        // the corner on the knot line: the image is the straight line
        let on_line = trim(0.0);
        for t in [0.0, 1.0, 2.5, 2.75, 3.0] {
            let uv = on_line.evaluate_point(t).unwrap();
            let image = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
            let line = Vec3::new(1.6 + 0.05 * t, 0.2 + 0.5 * t, 0.0);
            assert!((image - line).length() < 1e-12, "{t}: {image:?}");
        }
        assert_eq!(
            failed_tests(&k, &on_line, Some(&surface)),
            Vec::<u64>::new()
        );
        // read without its surface it is a corner
        assert_eq!(failed_tests(&k, &on_line, None), vec![7]);

        // the same corner off the knot line: the image turns with it
        assert_eq!(failed_tests(&k, &trim(0.3), Some(&surface)), vec![7]);

        // a surface whose image of the corner is not finite decides nothing: the corner
        // is reported as it reads in the parameters
        let mut broken = net;
        broken[3][0] = CPoint::new(f64::NAN, 0.0, 0.0, NOW);
        let broken =
            Surface::from(BSplineSurface::from_data(6, 1, 3, 1, 10, 3, &broken, &u, &v).unwrap());
        assert!(failed_tests(&k, &on_line, Some(&broken)).contains(&7));
    }

    /// #22184's cubic: from (-30, -20) to (30, 15) through (-10, 20) and `leg`.
    fn issue_22184_cubic(leg: [f64; 2]) -> BSplineCurve {
        let pts = [[-30.0, -20.0], [-10.0, 20.0], leg, [30.0, 15.0]].map(|[x, y]| [x, y, 0.0]);
        curve(3, &pts, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])
    }

    /// The last control of #22184's cubic: `leg` from its end at 225 degrees. At t = 1 the
    /// velocity is 3 leg u (u the unit direction from that control to the end) and the
    /// acceleration 6 (P1 - 2 P2 + P3), so the radius of curvature there is
    /// |v|^3 / |v x a| = 1.5 leg^2 / |u x (P1 - P3)| = 1.5 leg^2 / (45 / sqrt 2):
    /// 1.18e-4 for leg 0.05.
    fn sharp_cubic(leg: f64) -> BSplineCurve {
        let ang = 225.0_f64.to_radians();
        issue_22184_cubic([30.0 + leg * det::cos(ang), 15.0 + leg * det::sin(ang)])
    }

    /// `pieces` are `c` cut exactly: they start and end where it does, meet consecutively
    /// at one parameter and one point, each passes test 14 and lies on `c`.
    fn assert_cut_exactly(k: &Kernel, c: &BSplineCurve, pieces: &[BSplineCurve]) {
        assert!(pieces.len() >= 2);
        let ends = |p: &BSplineCurve| {
            let i = p.natural_interval();
            [
                p.evaluate_point(i.min()).unwrap(),
                p.evaluate_point(i.max()).unwrap(),
            ]
        };
        let whole = c.natural_interval();
        assert_eq!(pieces[0].natural_interval().min(), whole.min());
        assert_eq!(
            pieces[pieces.len() - 1].natural_interval().max(),
            whole.max()
        );
        assert_eq!(ends(&pieces[0])[0], ends(c)[0]);
        assert_eq!(ends(&pieces[pieces.len() - 1])[1], ends(c)[1]);
        for w in pieces.windows(2) {
            // consecutive pieces meet at one parameter and one point
            assert_eq!(w[0].natural_interval().max(), w[1].natural_interval().min());
            assert_eq!(ends(&w[0])[1], ends(&w[1])[0]);
        }
        for p in pieces {
            assert_eq!(p.small_radius(k).unwrap(), SmallRadius::Nowhere);
            // the same curve: the piece's middle is the whole curve's point there
            let t = p.natural_interval().evaluate(0.5);
            let d = p.evaluate_point(t).unwrap() - c.evaluate_point(t).unwrap();
            assert!(d.length() <= 1e-12, "{d:?}");
        }
    }

    #[test]
    fn a_cubic_that_turns_sharply_at_its_end_is_cut_there_exactly() {
        // #22184: the radius of curvature falls to 1.2e-4 at t = 1, below test 14's 7.0e-3
        // (the curve's size over 1e4)
        let k = Kernel::default();
        let c = sharp_cubic(0.05);
        assert_eq!(c.small_radius(&k).unwrap(), SmallRadius::End(1));
        let pieces = c.split_sharp_ends(&k).unwrap().expect("cut");
        assert_cut_exactly(&k, &c, &pieces);
    }

    #[test]
    fn a_cubic_that_turns_sharply_at_its_start_is_cut_there_exactly() {
        // #22184's cubic with its controls reversed: the same curve read from (30, 15), the
        // sharp turn at t = 0
        let k = Kernel::default();
        let ang = 225.0_f64.to_radians();
        let pts = [
            [30.0, 15.0],
            [30.0 + 0.05 * det::cos(ang), 15.0 + 0.05 * det::sin(ang)],
            [-10.0, 20.0],
            [-30.0, -20.0],
        ]
        .map(|[x, y]| [x, y, 0.0]);
        let c = curve(3, &pts, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(c.small_radius(&k).unwrap(), SmallRadius::End(0));
        let pieces = c.split_sharp_ends(&k).unwrap().expect("cut");
        assert_cut_exactly(&k, &c, &pieces);
    }

    /// #15301: `x = 3t - t^3`, `y = h t^3`, with `h = 0.01`. The radius of curvature is
    /// `|C'|^3 / |C' x C''| = 1.5 ((1 - t^2)^2 + h^2 t^4)^1.5 / (h t)`: smallest at
    /// `1 - t = 5 h^2 / 12 = 4.2e-5` to first order, inside the curve, where it is
    /// `1.5 h^2 = 1.5e-4`, below the curve's size (2) over 1e4.
    const BESIDE_END: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.01, 0.0],
    ];

    #[test]
    fn a_cubic_that_turns_sharply_beside_an_end_is_cut_there_exactly() {
        let k = Kernel::default();
        let mut reversed = BESIDE_END;
        reversed.reverse();
        for (pts, bend) in [(BESIDE_END, 1.0 - 4.2e-5), (reversed, 4.2e-5)] {
            let c = curve(3, &pts, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
            let (small, at) = c.read_small_radius(&k).unwrap();
            assert_eq!(small, SmallRadius::Elsewhere);
            let at = at.expect("the bend is inside the curve");
            assert!((at - bend).abs() < 1e-5, "{at}");
            let pieces = c.split_sharp_ends(&k).unwrap().expect("cut");
            assert_cut_exactly(&k, &c, &pieces);
            for p in &pieces {
                assert!(p.assert_valid(&k, None, false, ObjectKey(0)).unwrap());
            }
        }
    }

    #[test]
    fn a_cubic_that_turns_sharply_inside_is_not_cut() {
        // (0, 0), (10, 10), (e, 10), (10, 0): at t = 1/2 the velocity is (0.75 e, 0) and the
        // acceleration (-3 e, -60), so for e = 0.01 the radius of curvature there is
        // |v|^3 / |v x a| = (0.75 e)^2 / 60 = 9.4e-7, far below test 14's tolerance (the
        // curve's size, about 14, over 1e4) and inside the curve: it is left as given
        let k = Kernel::default();
        let pts = [[0.0, 0.0], [10.0, 10.0], [0.01, 10.0], [10.0, 0.0]].map(|[x, y]| [x, y, 0.0]);
        let c = curve(3, &pts, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(c.small_radius(&k).unwrap(), SmallRadius::Elsewhere);
        // no piece at an end both holds the bend and passes
        assert!(c.split_sharp_ends(&k).unwrap().is_none());
    }

    #[test]
    fn a_cubic_too_sharp_at_its_end_to_cut_off_is_not_cut() {
        // leg 1e-3: the radius at t = 1 is 1.5e-6 / 31.82 = 4.7e-8 (`sharp_cubic`). A piece
        // cut off there has a tolerance of its average speed over 1e4, which tends to the
        // end's speed, 3 leg = 3e-3, over 1e4 = 3e-7 as the piece shrinks, and the speed
        // only grows away from the end: no piece passes, so the curve is left as given
        let k = Kernel::default();
        let c = sharp_cubic(1e-3);
        assert_eq!(c.small_radius(&k).unwrap(), SmallRadius::End(1));
        assert!(c.split_sharp_ends(&k).unwrap().is_none());
    }

    #[test]
    fn a_cubic_with_an_ordinary_end_is_not_cut() {
        // #22184's ordinary profile: the last control (18, 12)
        let k = Kernel::default();
        let c = issue_22184_cubic([18.0, 12.0]);
        assert_eq!(c.small_radius(&k).unwrap(), SmallRadius::Nowhere);
        assert!(c.split_sharp_ends(&k).unwrap().is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
