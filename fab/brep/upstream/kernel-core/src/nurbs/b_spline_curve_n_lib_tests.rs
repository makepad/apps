
    use super::*;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;

    /// The removal certificate bounds the move at every parameter, sees a control point
    /// the removal did not put there, and refuses a curve whose knots do not fit.
    #[test]
    fn the_removal_certificate_bounds_the_move_and_sees_a_moved_point() {
        let pw = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.5, NOW),
            CPoint::new(3.0, 3.0, -1.0, NOW),
            CPoint::new(4.0, 1.0, 2.0, NOW),
            CPoint::new(6.0, 0.0, 1.0, NOW),
        ];
        let u = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 2.5, 2.5, 2.5];
        let before = Curve::new(pw, 3, u).unwrap();
        let removal = before.remove_knot(1.0, 1, 10.0).unwrap();
        assert_eq!(removal.removed, 1);
        let after = BSplineCurve::from_gw_nurb(3, &removal.curve);
        let after = nurb_of(&after, OP_REMOVE_CERT).unwrap().clone();
        let bound = removal_moves_at_most(&before, &after, 1.0, 1).unwrap();
        let sampled = |a: &Curve, b: &Curve| {
            let (ca, cb) = (
                BSplineCurve::from_gw_nurb(3, a),
                BSplineCurve::from_gw_nurb(3, b),
            );
            (0..=250)
                .map(|j| {
                    let t = 0.01 * f64::from(j);
                    let (p, q) = (ca.evaluate_point(t).unwrap(), cb.evaluate_point(t).unwrap());
                    p.distance(q)
                })
                .fold(0.0_f64, f64::max)
        };
        let moved = sampled(&before, &after);
        assert!(moved > 0.1 && moved <= bound, "{moved} {bound}");
        // the first control point moved by 1e-3, which the reinsertion maps to itself
        let mut nudged = after.clone();
        nudged.cpts_mut()[0].x += 1e-3;
        let b2 = removal_moves_at_most(&before, &nudged, 1.0, 1).unwrap();
        assert!(
            b2 >= bound.max(1e-3) && b2 >= sampled(&before, &nudged),
            "{b2}"
        );
        // the knot reinserted twice does not give the curve's knots
        assert!(removal_moves_at_most(&before, &after, 1.0, 2).is_none());
    }

    fn cubic() -> BSplineCurve {
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0],
            [3.0, 3.0, 1.0],
            [5.0, 1.0, 0.0],
            [6.0, -1.0, 2.0],
            [8.0, 0.0, 0.0],
        ];
        let u = [0.0, 0.0, 0.0, 0.0, 0.3, 0.6, 1.0, 1.0, 1.0, 1.0];
        let mut c = allocate_nurb_curve(5, 3, 9).unwrap();
        for (d, s) in c.cpts_mut().iter_mut().zip(pts) {
            *d = CPoint::new(s[0], s[1], s[2], NOW);
        }
        c.knots_mut().copy_from_slice(&u);
        BSplineCurve::from_nurb(c, 3, false)
    }

    /// The fork's tangent-end call (cd47efd): degree 3, a zero start vector and a
    /// start second derivative, at given stations on [1, 3]. The fit reproduces
    /// X(t) = (s^2, s^3, 2 s^2 - s^3), s = t - 1, which lies in its spline space.
    #[test]
    fn interpolating_curve_at_given_params() {
        let x = |t: f64| {
            let s = t - 1.0;
            Vec3::new(s * s, s * s * s, 2.0 * s * s - s * s * s)
        };
        let u = [1.0, 1.1, 1.5, 2.2, 3.0];
        let pts: Vec<Point3> = u.iter().map(|&t| x(t)).collect();
        let d1 = [Vec3::ZERO];
        let d2 = [Vec3::new(2.0, 0.0, 4.0)];
        let c = BSplineCurve::create_interpolating_curve_with_params(
            ParamMethod::Uniform,
            3,
            3,
            &pts,
            &d1,
            Some(&d2),
            false,
            Some(&u),
        )
        .unwrap();
        for i in 0..=40 {
            let t = 1.0 + 2.0 * f64::from(i) / 40.0;
            let p = c.evaluate_point(t).unwrap();
            assert!((p - x(t)).length() < 1e-12, "t = {t}: {p:?}");
        }
        let d = c.evaluate(1.0, 2, false, false).unwrap();
        assert!(d[1].length() < 1e-12);
        assert!((d[2] - d2[0]).length() < 1e-11);

        // None is the pinned routine.
        let a = BSplineCurve::create_interpolating_curve(
            ParamMethod::ChordLength,
            3,
            3,
            &pts,
            &d1,
            Some(&d2),
            false,
        )
        .unwrap();
        let b = BSplineCurve::create_interpolating_curve_with_params(
            ParamMethod::ChordLength,
            3,
            3,
            &pts,
            &d1,
            Some(&d2),
            false,
            None,
        )
        .unwrap();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));

        // Degree 1 with two points and parameters: no line-segment shortcut, the
        // domain is the parameters'.
        let two = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 2.0, 0.0)];
        let l = BSplineCurve::create_interpolating_curve_with_params(
            ParamMethod::Uniform,
            3,
            1,
            &two,
            &[],
            None,
            false,
            Some(&[2.0, 6.0]),
        )
        .unwrap();
        let m = l.evaluate_point(3.0).unwrap();
        assert!((m - Vec3::new(1.0, 0.5, 0.0)).length() < 1e-15);

        // Refused: wrong count, not strictly increasing, a vector per point.
        let bad = |params: &[f64], vectors: &[Vec3]| {
            BSplineCurve::create_interpolating_curve_with_params(
                ParamMethod::Uniform,
                3,
                3,
                &pts,
                vectors,
                None,
                false,
                Some(params),
            )
        };
        assert!(matches!(
            bad(&u[..4], &[]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            bad(&[1.0, 1.1, 1.1, 2.2, 3.0], &[]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            bad(&[1.0, 1.1, f64::NAN, 2.2, 3.0], &[]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            bad(&u, &[Vec3::ZERO; 5]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn spacing_drops_weight() {
        let a = CPoint::new(3.0, 4.0, 0.0, 2.0);
        let b = CPoint::new(0.0, 0.0, 0.0, 1.0);
        assert_eq!(control_point_spacing(a, b), 5.0);
    }

    #[test]
    fn arc_and_helix() {
        let f = Axis2Placement::default();
        let c = BSplineCurve::approximate_arc(3, None, &f, 2.0, 0.0, 90.0, 0.01).unwrap();
        let e = c.ends().unwrap();
        assert!((e.start - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-12);
        assert!((e.end - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-9);
        assert!(BSplineCurve::approximate_arc(3, None, &f, 0.0, 0.0, 90.0, 0.01).is_err());
        let h = BSplineCurve::create_helix_segment(&HelixSpec {
            frame: f,
            height: 20.0,
            radius_start: 0.25,
            radius_end: 0.25,
            num_turns: 0.25,
            right_handed: true,
            approx_tol: 1e-7,
        })
        .unwrap();
        assert_eq!(h.form(), BSplineCurveForm::HelicalArc);
        assert!(BSplineCurve::create_helix_segment(&HelixSpec {
            frame: f,
            height: -1.0,
            radius_start: 0.25,
            radius_end: 0.25,
            num_turns: 1.0,
            right_handed: true,
            approx_tol: 1e-7,
        })
        .is_err());
    }

    #[test]
    fn interpolate_and_extend() {
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(4.0, 4.0, 0.0),
            Vec3::new(8.0, 4.0, 0.0),
        ];
        let c = BSplineCurve::interpolate_points(
            &pts,
            None,
            3,
            None,
            None,
            false,
            ParamMethod::ChordLength,
        )
        .unwrap();
        assert_eq!(c.degree().unwrap(), 3);
        let ext = c
            .create_extended_curve(1.5, ContinuityType::CInfinity, false)
            .unwrap()
            .unwrap();
        assert!(ext.natural_interval().max() > 1.0);
        assert!(c
            .create_extended_curve(0.5, ContinuityType::CInfinity, true)
            .unwrap()
            .is_none());
        assert_eq!(
            b_spline_cause(c.create_extended_curve(1.5, ContinuityType::C0, true)),
            BSplineFailure::ContinuityNotExtendable {
                continuity: ContinuityType::C0
            }
        );
        let line = BSplineCurve::create_interpolating_curve(
            ParamMethod::ChordLength,
            3,
            1,
            &pts[..2],
            &[],
            None,
            true,
        )
        .unwrap();
        assert_eq!(line.degree().unwrap(), 1);
    }

    #[test]
    fn knots_edit_and_trim() {
        let mut c = cubic();
        c.insert_one_knot(0.45, 2).unwrap();
        assert_eq!(c.number_natural_knots().unwrap(), 12);
        c.insert_knots(&[0.1, 0.2]).unwrap();
        assert_eq!(c.number_natural_knots().unwrap(), 14);
        let mut d = cubic();
        d.insert_one_knot(0.45, 1).unwrap();
        d.dampen_knot_spacing(2.0, 2).unwrap();
        assert_eq!(
            d.knots(None).unwrap().0,
            vec![0.0, 0.3, 0.45, 0.6, 0.8, 1.0]
        );
        assert_eq!(d.number_natural_knots().unwrap(), 13);
        let mut e = cubic();
        assert!(matches!(
            e.dampen_knot_spacing(0.5, 1),
            Err(SolidError::NotConverged { .. })
        ));
        let k = Kernel::default();
        let mut t = cubic();
        let mut ivl = Extent1d::from_min_max(0.2, 0.8);
        t.trim(&k, &mut ivl, TrimMode::Notify).unwrap();
        assert_eq!(t.natural_interval(), Extent1d::from_min_max(0.2, 0.8));
        let mut ivl = Extent1d::from_min_max(-5.0, 0.5);
        assert!(cubic().trim(&k, &mut ivl, TrimMode::Notify).is_err());
    }

    // Two rational quarter circles. A trim just before or after the middle knot
    // leaves an end span shorter than the 3D zone tolerance in UV units, although
    // lifting it onto a plane scaled by 38 makes it longer than that tolerance.
    fn short_span_arc(dim: u64) -> BSplineCurve {
        let r = 0.14;
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let points = [
            CPoint::new(r, 0.0, 0.0, NOW),
            CPoint::new(r * w, r * w, 0.0, w),
            CPoint::new(0.0, r, 0.0, NOW),
            CPoint::new(-r * w, r * w, 0.0, w),
            CPoint::new(-r, 0.0, 0.0, NOW),
        ];
        let mut nurb = allocate_nurb_curve(4, 2, 7).unwrap();
        nurb.cpts_mut().copy_from_slice(&points);
        nurb.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
        BSplineCurve::from_nurb(nurb, dim, false)
    }

    fn lifted_trim_gap(original: &BSplineCurve, trimmed: &BSplineCurve, ivl: Extent1d) -> f64 {
        (0..=64)
            .map(|i| {
                let t = ivl.evaluate(f64::from(i) / 64.0);
                let delta =
                    trimmed.evaluate_point(t).unwrap() - original.evaluate_point(t).unwrap();
                let gap = (38.0 * delta).length();
                assert!(gap.is_finite());
                gap
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn trim_uses_caller_zone_tolerance_for_short_end_span() {
        let k = Kernel::default();
        let original = short_span_arc(3);
        let interval = Extent1d::from_min_max(0.5 - 3.5e-6, 0.9);
        let mut standalone = original.clone();
        let mut standalone_interval = interval;
        standalone
            .trim(&k, &mut standalone_interval, TrimMode::Silent)
            .unwrap();

        let mut owned = original.clone();
        let mut owned_interval = interval;
        owned
            .trim_with_zone_tol(&mut owned_interval, TrimMode::Silent, 1e-9)
            .unwrap();
        assert_eq!(owned_interval, interval);
        assert_eq!(owned.natural_interval(), interval);
        assert_eq!(
            owned.knots(None).unwrap().0,
            vec![interval.min(), 0.5, interval.max()]
        );
        assert_ne!(owned.nurb, standalone.nurb);
        assert!(lifted_trim_gap(&original, &owned, interval) < 1e-12);
        assert!(lifted_trim_gap(&original, &standalone, interval) > k.tolerances.zone_tol_3d);
    }

    // The rational half circle of radius `r` about the origin in z = 0 (two quarters,
    // the middle knot at 0.5), a model curve: every control point carries its weight, as
    // a rational NURB's do (`N_IsCrvRat` reads the first; `NOW` marks no weight).
    fn half_circle(r: f64) -> BSplineCurve {
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let points = [
            CPoint::new(r, 0.0, 0.0, 1.0),
            CPoint::new(r * w, r * w, 0.0, w),
            CPoint::new(0.0, r, 0.0, 1.0),
            CPoint::new(-r * w, r * w, 0.0, w),
            CPoint::new(-r, 0.0, 0.0, 1.0),
        ];
        let mut nurb = allocate_nurb_curve(4, 2, 7).unwrap();
        nurb.cpts_mut().copy_from_slice(&points);
        nurb.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
        BSplineCurve::from_nurb(nurb, 3, false)
    }

    // The largest distance of the curve from the circle of radius `r` about the origin.
    fn off_circle(c: &BSplineCurve, r: f64) -> f64 {
        let ivl = c.natural_interval();
        (0..=256)
            .map(|i| {
                let p = c
                    .evaluate_point(ivl.evaluate(f64::from(i) / 256.0))
                    .unwrap();
                (p.length() - r).abs()
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn wr_575_trim_keeps_a_rational_short_end_span_on_the_circle() {
        // #1529: a trim 1e-7 from the middle knot of a radius 16 half circle leaves an end
        // span of about 3.5e-6, shorter than the 3D zone tolerance
        let r = 16.0;
        let fixed = Kernel::default();
        for (min, max) in [(0.5 - 1e-7, 0.9), (0.1, 0.5 + 1e-7)] {
            let ivl = Extent1d::from_min_max(min, max);
            let mut kept = half_circle(r);
            let mut kept_ivl = ivl;
            kept.trim(&fixed, &mut kept_ivl, TrimMode::Notify).unwrap();
            assert_eq!(kept.knots(None).unwrap().0, vec![min, 0.5, max]);
            let off = off_circle(&kept, r);
            assert!(off < 1e-12 * r, "{ivl:?}: kept span {off} off the circle");
        }
    }

    // Test indices `assert_valid` reports for `c`.
    fn failed_checks(k: &Kernel, c: &BSplineCurve) -> (bool, Vec<u64>) {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        let mut list = AssertArray::new();
        let ok = c
            .assert_valid(k, Some(&mut list), false, ObjectKey(1))
            .unwrap();
        let idx = (0..list.len())
            .filter_map(|i| list.get(i).map(|r| r.test_index))
            .collect();
        (ok, idx)
    }

    #[test]
    fn issue_2090_kept_rational_end_span_passes_check_test_15() {
        // #2090: a kept end span 1e-8 of the parameter long leaves its three control
        // points about 2e-7 apart, within the 1e-6 pole tolerance of check test #15; the
        // trim then ends at the interior knot, on the circle
        let r = 16.0;
        let fixed = Kernel::default();
        let full = half_circle(r);
        // (d, whether the short span is kept)
        for (d, kept) in [
            (1e-7, true),
            (1e-8, false),
            (2e-9, false),
            (1e-9, false),
            (1e-10, false),
        ] {
            for head in [true, false] {
                let (min, max) = if head { (0.5 - d, 0.9) } else { (0.1, 0.5 + d) };
                let ivl = Extent1d::from_min_max(min, max);
                let mut c = half_circle(r);
                let mut c_ivl = ivl;
                c.trim(&fixed, &mut c_ivl, TrimMode::Notify).unwrap();
                let knots = c.knots(None).unwrap().0;
                if kept {
                    assert_eq!(knots, vec![min, 0.5, max], "d {d}, head {head}");
                    assert_eq!(c_ivl, ivl);
                } else if head {
                    assert_eq!(knots, vec![0.5, max], "d {d}");
                    assert_eq!(c_ivl, Extent1d::from_min_max(0.5, max));
                } else {
                    assert_eq!(knots, vec![min, 0.5], "d {d}");
                    assert_eq!(c_ivl, Extent1d::from_min_max(min, 0.5));
                }
                assert_eq!(c.natural_interval(), c_ivl);
                // the conic is still kept
                let off = off_circle(&c, r);
                assert!(off < 1e-12 * r, "d {d}, head {head}: {off} off the circle");
                // the end within the pole tolerance of the requested point
                let ends = c.ends().unwrap();
                let want_start = full.evaluate_point(min).unwrap();
                let want_end = full.evaluate_point(max).unwrap();
                assert!(
                    (ends.start - want_start).length() < 1e-6,
                    "d {d}, head {head}"
                );
                assert!((ends.end - want_end).length() < 1e-6, "d {d}, head {head}");
                let (ok, idx) = failed_checks(&fixed, &c);
                assert!(ok && !idx.contains(&15), "d {d}, head {head}: {idx:?}");
            }
        }
    }

    #[test]
    fn issue_2424_both_pieces_of_a_split_end_at_the_same_parameter() {
        // #2424: an edge split `d` from the middle knot of a radius 16 half circle. Where
        // the span between the split and the knot is a pole (#2090), the trim ends at the
        // knot whichever side of the split it keeps, so the two pieces, and the UV trims
        // split at the edge's end, meet at one parameter; a longer span is kept on both
        // sides and the split stays where it was asked
        let r = 16.0;
        let fixed = Kernel::default();
        // (d, where the pieces meet)
        for (d, meet) in [
            (1e-8, 0.5),
            (-1e-8, 0.5),
            (1e-7, 0.5 + 1e-7),
            (-1e-7, 0.5 - 1e-7),
        ] {
            let split = 0.5 + d;
            let mut before = half_circle(r);
            let mut before_ivl = Extent1d::from_min_max(0.1, split);
            before
                .trim(&fixed, &mut before_ivl, TrimMode::Notify)
                .unwrap();
            let mut after = half_circle(r);
            let mut after_ivl = Extent1d::from_min_max(split, 0.9);
            after
                .trim(&fixed, &mut after_ivl, TrimMode::Notify)
                .unwrap();
            assert_eq!(before_ivl, Extent1d::from_min_max(0.1, meet), "d {d}");
            assert_eq!(after_ivl, Extent1d::from_min_max(meet, 0.9), "d {d}");
            assert_eq!(before.natural_interval(), before_ivl, "d {d}");
            assert_eq!(after.natural_interval(), after_ivl, "d {d}");
            // the interval alone is the one the trim makes
            let mut only = Extent1d::from_min_max(split, 0.9);
            half_circle(r)
                .trim(&fixed, &mut only, TrimMode::IntervalOnly)
                .unwrap();
            assert_eq!(only, after_ivl, "d {d}");
            for c in [&before, &after] {
                let off = off_circle(c, r);
                assert!(off < 1e-12 * r, "d {d}: {off} off the circle");
                let (ok, idx) = failed_checks(&fixed, c);
                assert!(ok && !idx.contains(&15), "d {d}: {idx:?}");
            }
        }
    }

    #[test]
    fn wr_575_split_pieces_of_a_circle_within_the_zone_tolerance_tile_as_asked() {
        // `intersect.curve_class_p5` gen0231 (#17404): a circle of radius 1e-6, its NURB
        // knots at the quarters, split into n equal pieces. Each 90-degree knot span is
        // within the 1e-5 zone tolerance, so no end moves to a knot: before, 0.2 moved to
        // 0.25 and 0.4 to 0.25, and [0, 0.25], [0.2, 0.4], [0.25, 0.5] overlapped
        use crate::curve::curve::p2::Curve as Geom;
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let r = 1e-6;
        let circle = Geom::from(
            Ellipse::new_circle(
                &k,
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Extent1d::from_min_max(0.0, 360.0),
                r,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        assert_eq!(circle.natural_interval(), Extent1d::from_min_max(0.0, 1.0));
        for n in 3..=8u32 {
            for j in 0..n {
                let ivl = Extent1d::from_min_max(
                    f64::from(j) / f64::from(n),
                    f64::from(j + 1) / f64::from(n),
                );
                let mut piece = circle.copy(&k).unwrap();
                let mut piece_ivl = ivl;
                piece.trim(&k, &mut piece_ivl, TrimMode::Notify).unwrap();
                // exactly the requested interval, so the pieces meet end to end
                assert_eq!(piece_ivl, ivl, "n {n}, piece {j}");
                assert_eq!(piece.natural_interval(), ivl, "n {n}, piece {j}");
                // the piece's ends are the circle's points there: a clamped curve ends at
                // its end control points, which the trim takes from the circle (rounding
                // of a few ulps of r), and the end-span cleanup moves only interior ones
                for t in [ivl.min(), ivl.max()] {
                    let want = circle.evaluate_point(&k, t).unwrap();
                    let got = piece.evaluate_point(&k, t).unwrap();
                    let gap = (got - want).length();
                    assert!(gap <= 1e-12 * r, "n {n}, piece {j}, t {t}: {gap}");
                }
            }
        }
    }

    #[test]
    fn wr_575_trim_end_moves_to_the_nearer_end_of_its_own_knot_span() {
        // a radius 16 half circle with a second knot 2e-9 past its middle knot: both ends
        // of the knot span [0.5, 0.5 + 2e-9] are within a pole of any end inside it. The
        // end moves to the nearer end of that span, the same answer for both sides of a
        // split; an end just past the second knot moves to it, never to 0.5 outside its
        // own span (whose piece to it is a pole too)
        let second = 0.5 + 2e-9;
        let with_second = |r: f64| {
            let mut c = half_circle(r);
            c.insert_one_knot(second, 1).unwrap();
            c
        };
        let c = with_second(16.0);
        let knots = c.knots(None).unwrap().0;
        assert_eq!(knots, vec![0.0, 0.5, second, 1.0]);
        let cur = c.nurb.as_ref().unwrap();
        for (t, nearer) in [
            (0.5 + 1.5e-9, second),
            (0.5 + 0.5e-9, 0.5),
            (second + 1e-9, second),
        ] {
            let got = knot_within_pole(cur, &knots, t, 1.0, ZONE_TOL_3D, 2).unwrap();
            assert_eq!(got, nearer, "t {t}");
        }
        // on a knot, outside the curve and NaN: the end stays
        for t in [0.5, second, -1.0, 2.0] {
            assert_eq!(
                knot_within_pole(cur, &knots, t, 1.0, ZONE_TOL_3D, 2).unwrap(),
                t
            );
        }
        assert!(knot_within_pole(cur, &knots, f64::NAN, 1.0, ZONE_TOL_3D, 2)
            .unwrap()
            .is_nan());
        // the same curve with radius 1e-6 is degenerate at the zone tolerance (its box is
        // 2e-6 across): every end stays as asked
        let tiny = with_second(1e-6);
        let tiny_cur = tiny.nurb.as_ref().unwrap();
        for t in [0.5 + 1.5e-9, 0.5 + 0.5e-9, second + 1e-9, 0.45] {
            let got = knot_within_pole(tiny_cur, &knots, t, 1.0, ZONE_TOL_3D, 2).unwrap();
            assert_eq!(got, t, "t {t}");
        }
    }

    #[test]
    fn wr_575_split_inside_a_short_knot_span_meets_at_the_knot_on_the_circle() {
        // a radius 16 half circle with a second knot 1e-7 past its middle knot (a knot
        // span about 4.5e-6 long, under the 1e-5 zone tolerance), split 1e-8 before the
        // second knot: the piece from the split to that knot (about 4.5e-7) is a pole, so
        // both pieces end at the knot and stay exactly on the circle, and neither has a
        // pole span for check test #15
        let r = 16.0;
        let k = Kernel::default();
        let second = 0.5 + 1e-7;
        let split = second - 1e-8;
        let with_second = || {
            let mut c = half_circle(r);
            c.insert_one_knot(second, 1).unwrap();
            c
        };
        let mut before = with_second();
        let mut before_ivl = Extent1d::from_min_max(0.1, split);
        before.trim(&k, &mut before_ivl, TrimMode::Notify).unwrap();
        let mut after = with_second();
        let mut after_ivl = Extent1d::from_min_max(split, 0.9);
        after.trim(&k, &mut after_ivl, TrimMode::Notify).unwrap();
        assert_eq!(before_ivl, Extent1d::from_min_max(0.1, second));
        assert_eq!(after_ivl, Extent1d::from_min_max(second, 0.9));
        assert_eq!(before.natural_interval(), before_ivl);
        assert_eq!(after.natural_interval(), after_ivl);
        for c in [&before, &after] {
            let off = off_circle(c, r);
            assert!(off < 1e-12 * r, "{off} off the circle");
            let (ok, idx) = failed_checks(&k, c);
            assert!(ok && !idx.contains(&15), "{idx:?}");
        }
    }

    #[test]
    fn wr_575_non_rational_short_end_span_is_still_removed() {
        let k = Kernel::default();
        // a polynomial (weights 1) curve with an interior knot at 0.5
        let points = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(10.0, 20.0, 0.0, NOW),
            CPoint::new(30.0, 30.0, 10.0, NOW),
            CPoint::new(40.0, 10.0, 0.0, NOW),
            CPoint::new(60.0, 0.0, 0.0, NOW),
        ];
        let mut nurb = allocate_nurb_curve(4, 2, 7).unwrap();
        nurb.cpts_mut().copy_from_slice(&points);
        nurb.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0]);
        let original = BSplineCurve::from_nurb(nurb, 3, false);
        let ivl = Extent1d::from_min_max(0.5 - 1e-8, 0.9);
        let mut a = original;
        let mut a_ivl = ivl;
        a.trim(&k, &mut a_ivl, TrimMode::Notify).unwrap();
        // upstream's `N_CrvRemoveDegenSegs`: the short span at the interior knot is gone
        // and the requested interval stays
        assert_eq!(a.knots(None).unwrap().0, vec![0.5 - 1e-8, 0.9]);
        assert_eq!(a_ivl, ivl);
        assert_eq!(a.natural_interval(), ivl);
    }

    #[test]
    fn uv_trim_keeps_short_head_and_tail_spans() {
        let k = Kernel::default();
        for mode in [TrimMode::Notify, TrimMode::Silent] {
            for (min, max) in [(0.5 - 3.5e-6, 0.9), (0.1, 0.5 + 3.5e-6)] {
                let original = short_span_arc(2);
                let mut trimmed = original.clone();
                let mut ivl = Extent1d::from_min_max(min, max);
                trimmed.trim(&k, &mut ivl, mode).unwrap();
                assert_eq!(ivl, Extent1d::from_min_max(min, max));
                assert_eq!(trimmed.natural_interval(), ivl);
                let gap = lifted_trim_gap(&original, &trimmed, ivl);
                assert!(gap < 1e-12, "{mode:?}, {ivl:?}: lifted gap {gap}");
                // The interior knot and both pieces must survive the trim.
                assert_eq!(trimmed.knots(None).unwrap().0, vec![min, 0.5, max]);
            }
        }
    }

    #[test]
    fn model_space_trim_still_removes_short_end_spans() {
        let k = Kernel::default();
        for (min, max) in [(0.5 - 3.5e-6, 0.9), (0.1, 0.5 + 3.5e-6)] {
            let original = short_span_arc(3);
            let ivl = Extent1d::from_min_max(min, max);
            let mut model = original.clone();
            let mut model_ivl = ivl;
            model.trim(&k, &mut model_ivl, TrimMode::Notify).unwrap();
            // upstream's `N_CrvRemoveDegenSegs` still runs on a model curve: the short
            // span at the interior knot is gone (a UV curve keeps it, above)
            assert_eq!(model.knots(None).unwrap().0, vec![min, max]);
            let gap = lifted_trim_gap(&original, &model, ivl);
            assert!(gap > k.tolerances.zone_tol_3d, "gap {gap}");
        }
    }

    // What the trim drops stays at the trimmed curve's end: the untrimmed curve's part
    // `[from, to]` lies in the hull of its control points, as the curve is not rational. So
    // each of those points within `bound` of the trimmed curve's point at `end` puts the whole
    // dropped image within `bound` of it: a closed bound, no samples.
    fn assert_dropped_part_within(
        original: &BSplineCurve,
        trimmed: &BSplineCurve,
        (from, to): (f64, f64),
        end: f64,
        bound: f64,
        label: &str,
    ) {
        let dropped = crv_trim(original.nurb.as_ref().unwrap(), from, to).unwrap();
        let at = trimmed.evaluate_point(end).unwrap();
        for c in dropped.cpts() {
            let gap = det::hypot(c.x - at.x, c.y - at.y);
            assert!(
                gap <= bound,
                "{label}: dropped control point {gap:e} from the end"
            );
        }
    }

    // The knots of `of` (with their multiplicities) that `into` lacks, for a refinement of
    // `into` onto the union of the two knot vectors.
    fn knots_lacking(of: &[f64], into: &[f64]) -> Vec<f64> {
        let mut lacking = Vec::new();
        for (at, &u) in of.iter().enumerate() {
            let rank = of[..at].iter().filter(|&&v| v == u).count();
            if into.iter().filter(|&&v| v == u).count() <= rank {
                lacking.push(u);
            }
        }
        lacking
    }

    // The partner #21524 certifies the trimmed UV curve on: the same curve as the edge's model
    // curve on the plane z = 0, trimmed with the same kernel to the same interval. A model
    // curve's trim takes out every span shorter than the zone tolerance (upstream's
    // `N_CrvRemoveDegenSegs`), so the partner also loses the UV curve's short non-pole span
    // (when there is one, the UV knot that bounds it lies near `short_near`). The knots are
    // the parameterisation: the UV knots are the partner's, bit for bit, plus that one. Without
    // a short span the two curves are one (same knot vector, same control points). With one,
    // the partner stretches a neighbour over the short span's parameters, which bends the
    // spans that share its knots. The gap between the two at one parameter is then bounded
    // over the whole interval, in closed form: refined onto the union of their knot vectors
    // (knot insertion leaves a curve as it is), both have one basis, and the difference curve
    // lies in the hull of the differences of their control points (no weights). That bound,
    // rounded up for the refinement's arithmetic, stays within the zone tolerance, the
    // bound an edge's curves meet at one parameter. An affine remap of the kept knots onto the
    // interval (the first version of this fix) moved every interior knot, and a shell's loop
    // then kept a gap (`issue_1818_mated_shell_wall`).
    fn assert_runs_with_partner(
        k: &Kernel,
        original: &BSplineCurve,
        trimmed: &BSplineCurve,
        ivl: Extent1d,
        short_near: Option<f64>,
        label: &str,
    ) {
        let mut partner = BSplineCurve::from_nurb(original.nurb.clone().unwrap(), 3, false);
        let mut partner_ivl = ivl;
        partner.trim(k, &mut partner_ivl, TrimMode::Notify).unwrap();
        assert_eq!(partner_ivl, ivl, "{label}");
        let uv_knots = trimmed.knots(None).unwrap().0;
        let partner_knots = partner.knots(None).unwrap().0;
        // the UV knots the partner does not have (bitwise): none, or the short span's
        let extra: Vec<f64> = uv_knots
            .iter()
            .copied()
            .filter(|u| !partner_knots.contains(u))
            .collect();
        assert_eq!(uv_knots.len(), partner_knots.len() + extra.len(), "{label}");
        let (uv, other) = (
            trimmed.nurb.as_ref().unwrap(),
            partner.nurb.as_ref().unwrap(),
        );
        match (short_near, extra.as_slice()) {
            (None, []) => {
                assert_eq!(uv.knots(), other.knots(), "{label}");
                assert_eq!(uv.cpts().len(), other.cpts().len(), "{label}");
                for (p, q) in uv.cpts().iter().zip(other.cpts()) {
                    let gap = det::hypot(p.x - q.x, p.y - q.y);
                    assert!(gap <= 8.0 * f64::EPSILON, "{label}: control point {gap:e}");
                }
            }
            (Some(near), &[s]) if (s - near).abs() < 1e-3 => {
                assert!(!uv.is_rational() && !other.is_rational(), "{label}");
                let refined = |c: &Curve, of: &Curve| {
                    let lacking = knots_lacking(of.knots(), c.knots());
                    if lacking.is_empty() {
                        c.clone()
                    } else {
                        c.refine(&lacking).unwrap()
                    }
                };
                let (uv, other) = (refined(uv, other), refined(other, uv));
                assert_eq!(uv.knots(), other.knots(), "{label}");
                let (mut gap, mut scale) = (0.0_f64, 0.0_f64);
                for (p, q) in uv.cpts().iter().zip(other.cpts()) {
                    gap = gap.max(det::hypot(p.x - q.x, p.y - q.y));
                    scale = scale.max(p.x.abs()).max(p.y.abs());
                }
                let bound = gap + 64.0 * f64::EPSILON * scale;
                assert!(bound <= ZONE_TOL_3D, "{label}: gap bound {bound:e}");
            }
            _ => panic!("{label}: UV knots {uv_knots:?}, the partner's {partner_knots:?}"),
        }
    }

    // A quadratic UV curve whose first span [0, 1e-4] is a pole (its three control points
    // coincide), with interior knots at 0.5 and 0.75; `reversed` gives the same curve run
    // backwards, its pole span at the end.
    fn pole_head_uv_curve(reversed: bool) -> BSplineCurve {
        let mut points = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 0.2, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(1.2, 0.3, 0.0, NOW),
        ];
        let mut knots = [0.0, 0.0, 0.0, 1e-4, 0.5, 0.75, 1.0, 1.0, 1.0];
        if reversed {
            points.reverse();
            knots.reverse();
            for u in &mut knots {
                *u = 1.0 - *u;
            }
        }
        let mut nurb = allocate_nurb_curve(5, 2, 8).unwrap();
        nurb.cpts_mut().copy_from_slice(&points);
        nurb.knots_mut().copy_from_slice(&knots);
        BSplineCurve::from_nurb(nurb, 2, false)
    }

    #[test]
    fn uv_trim_with_a_pole_end_keeps_its_short_other_end() {
        let k = Kernel::default();
        // The trim keeps the pole span at one end and a span of 1e-6 at the other end,
        // past an interior knot. The curve's speed there is about 2.2, so that span is
        // about 2.2e-6 long, below the zone tolerance (1e-5), but it is no pole.
        for reversed in [false, true] {
            let original = pole_head_uv_curve(reversed);
            let (ivl, kept) = if reversed {
                (
                    Extent1d::from_min_max(0.25 - 1e-6, 1.0),
                    (0.25 - 1e-6, 1.0 - 1e-4),
                )
            } else {
                (
                    Extent1d::from_min_max(0.0, 0.75 + 1e-6),
                    (1e-4, 0.75 + 1e-6),
                )
            };
            let mut trimmed = original.clone();
            let mut trimmed_ivl = ivl;
            trimmed
                .trim(&k, &mut trimmed_ivl, TrimMode::Notify)
                .unwrap();
            assert_eq!(trimmed_ivl, ivl, "reversed {reversed}");
            assert_eq!(trimmed.natural_interval(), ivl, "reversed {reversed}");

            let label = format!("reversed {reversed}");
            // Only the pole span goes, as upstream's removal takes it out: the short
            // non-pole span keeps its knot and its control points (those of the exact
            // restriction), and the rest runs at the partner's parameters.
            assert_eq!(trimmed.knots(None).unwrap().0.len(), 4, "{label}");
            let short_near = if reversed { 0.25 } else { 0.75 };
            assert_runs_with_partner(&k, &original, &trimmed, ivl, Some(short_near), &label);
            let restriction = crv_trim(original.nurb.as_ref().unwrap(), kept.0, kept.1).unwrap();
            let (cpts, kept_cpts) = (trimmed.nurb.as_ref().unwrap().cpts(), restriction.cpts());
            let short_span = 3;
            if reversed {
                assert_eq!(cpts[..short_span], kept_cpts[..short_span], "{label}");
            } else {
                let (n, m) = (cpts.len(), kept_cpts.len());
                assert_eq!(
                    cpts[n - short_span..],
                    kept_cpts[m - short_span..],
                    "{label}"
                );
            }
            // the ends stay on the curve's ends (the pole is one point)
            for t in [ivl.min(), ivl.max()] {
                let gap = trimmed.evaluate_point(t).unwrap() - original.evaluate_point(t).unwrap();
                assert!(gap.length() <= 4.0 * f64::EPSILON, "reversed {reversed}");
            }
            // the dropped pole span stays within the pole tolerance of that end
            let (dropped, end) = if reversed {
                ((kept.1, ivl.max()), ivl.max())
            } else {
                ((ivl.min(), kept.0), ivl.min())
            };
            let pole_tol = ZONE_TOL_3D / 10.0;
            assert_dropped_part_within(&original, &trimmed, dropped, end, pole_tol, &label);
            // and check test #15 finds no pole
            assert!(!trimmed.has_internal_pole(&k, ZONE_TOL_3D / 10.0).unwrap());
        }
    }

    // A quadratic UV curve with the knots `knots` and the control points `xs` on the u
    // axis.
    fn uv_curve_on_u_axis(knots: &[f64], xs: &[f64]) -> BSplineCurve {
        let mut nurb = allocate_nurb_curve(xs.len() - 1, 2, knots.len() - 1).unwrap();
        for (cpt, &x) in nurb.cpts_mut().iter_mut().zip(xs) {
            *cpt = CPoint::new(x, 0.0, 0.0, NOW);
        }
        nurb.knots_mut().copy_from_slice(knots);
        BSplineCurve::from_nurb(nurb, 2, false)
    }

    #[test]
    fn uv_trim_removes_the_whole_run_of_pole_spans_at_an_end() {
        let k = Kernel::default();
        let pole_tol = ZONE_TOL_3D / 10.0;
        // (curve, where the first span that is no pole starts); the trim's end at 0.9
        // moves only the last two control points. In the first curve the second span is
        // no pole on the curve's control points (0, 0, 1.1e-6), and it would be none on
        // the exact restriction either, which starts at C(1e-4) = (0, 0); but the removal
        // keeps the end control point (0.8e-6, 0), and then it is one. In the second the
        // second span is a pole longer than the zone tolerance mapped to the parameter
        // (1e-5 / 0.18 at the start).
        let cases = [
            (
                uv_curve_on_u_axis(
                    &[0.0, 0.0, 0.0, 1e-4, 2e-4, 0.5, 1.0, 1.0, 1.0],
                    &[0.8e-6, 0.0, 0.0, 1.1e-6, 0.5, 1.0],
                ),
                2e-4,
            ),
            (
                uv_curve_on_u_axis(
                    &[0.0, 0.0, 0.0, 1e-5, 1e-2, 0.5, 1.0, 1.0, 1.0],
                    &[0.0, 0.9e-6, 0.0, 0.9e-6, 0.5, 1.0],
                ),
                1e-2,
            ),
        ];
        for (at, (original, kept)) in cases.into_iter().enumerate() {
            let ivl = Extent1d::from_min_max(0.0, 0.9);
            let mut trimmed = original.clone();
            let mut trimmed_ivl = ivl;
            trimmed
                .trim(&k, &mut trimmed_ivl, TrimMode::Notify)
                .unwrap();
            assert_eq!(trimmed_ivl, ivl, "case {at}");
            assert_eq!(trimmed.natural_interval(), ivl, "case {at}");
            let label = format!("case {at}");
            // two spans are left, those of [kept, 0.9]; with no short span that is no
            // pole, the UV curve runs with its partner on all of them
            assert_eq!(trimmed.knots(None).unwrap().0.len(), 3, "{label}");
            assert_runs_with_partner(&k, &original, &trimmed, ivl, None, &label);
            assert!(!trimmed.has_internal_pole(&k, pole_tol).unwrap(), "{label}");
            // the two dropped pole spans stay within twice the pole tolerance each of the
            // trimmed curve's start
            let bound = 4.0 * pole_tol;
            assert_dropped_part_within(&original, &trimmed, (0.0, kept), 0.0, bound, &label);
        }
    }

    #[test]
    fn uv_trim_fix_preserves_interval_only_and_curve_dispatch() {
        let k = Kernel::default();
        let original = short_span_arc(2);
        let mut untouched = original.clone();
        let mut ivl = Extent1d::from_min_max(0.5 - 3.5e-6, 0.9);
        untouched
            .trim(&k, &mut ivl, TrimMode::IntervalOnly)
            .unwrap();
        assert_eq!(untouched.nurb, original.nurb);

        let mut curve = crate::curve::curve::Curve::from(original.clone());
        curve.trim(&k, &mut ivl, TrimMode::Silent).unwrap();
        for i in 0..=64 {
            let t = ivl.evaluate(f64::from(i) / 64.0);
            let delta = curve.evaluate_point(&k, t).unwrap() - original.evaluate_point(t).unwrap();
            assert!((38.0 * delta).length() < 1e-12);
        }
    }

    /// #33565, both cases. Asking for the tangent the start already has, while moving it, only
    /// moves the end region: the curve keeps bending the way it did there (the "to" frame was
    /// the "from" one turned over, so cross(C', C'') changed sign). And a rational end's
    /// tangent is along its first two points themselves, so the tangent asked is the one the
    /// result has (it was 37.6 degrees off, turned from the weighted points' difference).
    #[test]
    fn deform_keeps_the_side_of_a_kept_tangent_and_reads_a_rational_tangent_from_its_points() {
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 1.0, 1.0];
        let curve = |pts: &[[f64; 3]]| {
            let cpts = pts
                .iter()
                .map(|[x, y, w]| CPoint::new(x * w, y * w, 0.0, if *w == 1.0 { NOW } else { *w }))
                .collect();
            BSplineCurve::from_nurb(Curve::new(cpts, 3, knots.clone()).unwrap(), 3, false)
        };
        let start = |c: &BSplineCurve| c.evaluate(0.0, 2, false, false).unwrap();
        let unit = |v: Vec3| v / v.length();

        let mut c = curve(&[
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [2.0, 1.5, 1.0],
            [3.0, 1.5, 1.0],
            [4.0, 1.0, 1.0],
            [5.0, 0.0, 1.0],
        ]);
        let before = start(&c);
        let bend = before[1].cross(before[2]).z;
        assert!((bend + 121.5).abs() < 1e-9, "{bend}");
        let end = c.ends().unwrap().end;
        c.deform_to_end_point_targets(
            Some(Vec3::new(0.0, 0.1, 0.0)),
            None,
            Some(Vec3::new(1.0, 1.0, 0.0)),
            InValueType::Specified,
            None,
            InValueType::Same,
        )
        .unwrap();
        let after = start(&c);
        assert!((after[0] - Vec3::new(0.0, 0.1, 0.0)).length() < 1e-12);
        assert!((unit(after[1]) - unit(before[1])).length() < 1e-12);
        // the end region only moved: the same derivatives, so the same bend
        assert!((after[1] - before[1]).length() < 1e-9, "{:?}", after[1]);
        assert!((after[2] - before[2]).length() < 1e-9, "{:?}", after[2]);
        assert!((c.ends().unwrap().end - end).length() < 1e-12);

        let mut r = curve(&[
            [5.0, 5.0, 1.0],
            [6.0, 5.0, 3.0],
            [7.0, 6.0, 1.0],
            [8.0, 6.0, 1.0],
            [9.0, 5.0, 1.0],
            [10.0, 5.0, 1.0],
        ]);
        assert!((unit(start(&r)[1]) - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-12);
        r.deform_to_end_point_targets(
            None,
            None,
            Some(Vec3::new(0.0, 1.0, 0.0)),
            InValueType::Specified,
            None,
            InValueType::Same,
        )
        .unwrap();
        let tangent = unit(start(&r)[1]);
        assert!(
            (tangent - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-12,
            "{tangent:?}"
        );
        assert!((start(&r)[0] - Vec3::new(5.0, 5.0, 0.0)).length() < 1e-12);

        // a target tangent too short to set the frame's plane as given, square to the
        // tangent and off the plane of the arbitrary perpendicular: the end turns, at both
        // ends, onto it, and is not flattened onto a line
        for at_start in [true, false] {
            let mut t = curve(&[
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [2.0, 1.0, 1.0],
                [3.0, 1.0, 1.0],
                [4.0, 0.0, 1.0],
                [5.0, 0.0, 1.0],
            ]);
            let tiny = Some(Vec3::new(0.0, 0.0, 1e-12));
            let (start_t, end_t) = if at_start { (tiny, None) } else { (None, tiny) };
            let (start_kind, end_kind) = if at_start {
                (InValueType::Specified, InValueType::Same)
            } else {
                (InValueType::Same, InValueType::Specified)
            };
            t.deform_to_end_point_targets(None, None, start_t, start_kind, end_t, end_kind)
                .unwrap();
            let u = if at_start { 0.0 } else { 1.0 };
            let d = t.evaluate(u, 2, false, false).unwrap();
            assert!(
                (unit(d[1]) - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-9,
                "{at_start}: {:?}",
                d[1]
            );
            assert!(d[1].cross(d[2]).length() > 1.0, "{at_start}: {:?}", d[2]);
        }
    }

    #[test]
    fn deform_and_backedges() {
        let mut c = cubic();
        c.deform_to_end_point_targets(
            Some(Vec3::new(0.0, 0.5, 0.0)),
            None,
            None,
            InValueType::Same,
            None,
            InValueType::Same,
        )
        .unwrap();
        let s = c.ends().unwrap().start;
        assert!((s - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-12);
        let mut q = cubic();
        q.degree_reduction(10.0, false).unwrap();
        assert_eq!(q.degree().unwrap(), 2);
        assert!(matches!(
            q.deform_to_end_point_targets(
                None,
                None,
                None,
                InValueType::Specified,
                None,
                InValueType::Same
            ),
            Err(e) if e.nurbs_failure()
                == Some(&NurbsFailure::BSpline(BSplineFailure::StartTangentNotGiven))
                && e.sm_status() == Some(crate::error::SM_ERR)
        ));
        // degree 2: elevated to 3 first (DegreeElevate)
        q.deform_to_end_point_targets(
            Some(Vec3::new(0.0, 0.5, 0.0)),
            None,
            None,
            InValueType::Same,
            None,
            InValueType::Same,
        )
        .unwrap();
        let s = q.ends().unwrap().start;
        assert!((s - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-12);
        let mut knot = 0.5;
        let r = cubic()
            .set_intersection_curve_through_point::<crate::nurbs::b_spline_surface::BSplineSurface>(
                &Kernel::default(),
                &mut knot,
                Vec3::new(4.0, 2.0, 0.0),
                None,
                &mut [],
                &[],
                &[],
                0.1,
            );
        // not an intersector-form curve
        assert!(matches!(
            r,
            Err(e) if e.nurbs_failure()
                == Some(&NurbsFailure::BSpline(BSplineFailure::NotIntersectionCurve))
                && e.sm_status() == Some(crate::error::SM_ERR)
        ));
    }

    /// The B-spline failure of `r`, after checking that it keeps the status `SM_ERR` it had
    /// as a phrase and has the class its cause names.
    fn b_spline_cause<T>(r: Result<T>) -> BSplineFailure {
        match r {
            Err(e) => {
                assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
                match e.nurbs_failure() {
                    Some(NurbsFailure::BSpline(b)) => {
                        assert_eq!(e.kind(), b.kind(), "{e:?}");
                        *b
                    }
                    other => panic!("{other:?}"),
                }
            }
            Ok(_) => panic!("the call succeeded"),
        }
    }

    /// The argument checks of the curve constructors and methods name their causes.
    #[test]
    fn argument_checks_name_their_causes() {
        use crate::error::ErrorKind;
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ];
        let three = [Vec3::new(1.0, 0.0, 0.0); 3];
        let par = ParamMethod::ChordLength;
        let b = b_spline_cause(cubic().approximate_rational_curve(0.1));
        assert_eq!(b, BSplineFailure::NotRational);
        assert_eq!(b.kind(), ErrorKind::Unsupported);
        let b = b_spline_cause(BSplineCurve::create_interpolating_curve(
            par,
            4,
            3,
            &pts,
            &[],
            None,
            false,
        ));
        assert_eq!(b, BSplineFailure::DimensionNot2Or3 { dim: 4 });
        assert_eq!(b.kind(), ErrorKind::InvalidInput);
        let b = b_spline_cause(BSplineCurve::create_interpolating_curve(
            par, 3, 3, &pts, &three, None, false,
        ));
        assert_eq!(b, BSplineFailure::TooManyVectors { given: 3 });
        let b = b_spline_cause(BSplineCurve::create_approximating_curve(
            5, par, 3, 3, &pts, &three, None,
        ));
        assert_eq!(b, BSplineFailure::TooManyVectors { given: 3 });
        // a count of 0 control points, though points are given
        let b = b_spline_cause(BSplineCurve::create_approximating_curve(
            0,
            par,
            3,
            3,
            &pts,
            &[],
            None,
        ));
        assert_eq!(b, BSplineFailure::NoControlPoints);
        let b = b_spline_cause(cubic().deform_to_end_point_targets(
            None,
            None,
            None,
            InValueType::Same,
            None,
            InValueType::Specified,
        ));
        assert_eq!(b, BSplineFailure::EndTangentNotGiven);
        assert_eq!(b.kind(), ErrorKind::InvalidInput);
        match b_spline_cause(cubic().degree_reduction(1e-12, false)) {
            b @ BSplineFailure::DegreeNotReducible { error, tolerance } => {
                assert_eq!(tolerance, 1e-12);
                assert!(error > tolerance, "{error}");
                assert_eq!(b.kind(), ErrorKind::NotWithinTolerance);
            }
            other => panic!("{other:?}"),
        }
        let mut line = BSplineCurve::create_line_segment(3, pts[0], pts[1]).unwrap();
        let b = b_spline_cause(line.degree_reduction(1.0, false));
        assert_eq!(b, BSplineFailure::DegreeTooLowToReduce { degree: 1 });
        assert_eq!(b.kind(), ErrorKind::InvalidInput);
    }

    #[test]
    fn compat_scale_and_points() {
        let mut v = vec![
            cubic(),
            BSplineCurve::approximate_arc(
                3,
                None,
                &Axis2Placement::default(),
                1.0,
                0.0,
                180.0,
                0.01,
            )
            .unwrap(),
        ];
        BSplineCurve::make_curves_compatible(&mut v, 1e-6).unwrap();
        assert_eq!(
            v[0].number_natural_knots().unwrap(),
            v[1].number_natural_knots().unwrap()
        );
        let mut w = vec![cubic(), cubic()];
        BSplineCurve::synchronize_knots_of_curves(&mut w, 1e-6).unwrap();
        let mut c = cubic();
        c.scale(2.0).unwrap();
        c.scale_knot_vector(5.0, 7.0).unwrap();
        assert_eq!(c.natural_interval(), Extent1d::from_min_max(5.0, 7.0));
        let (p, t) = cubic().equally_spaced_points(0.0, 1.0, 5, 1e-3).unwrap();
        assert_eq!((p.len(), t.len()), (6, 6));
        let mut r = cubic();
        r.reparametrize_with_arc_length().unwrap();
        assert!(BSplineCurve::new(3).scale(1.0).is_err());
    }

    #[test]
    fn dampen_absurd_multiplicity_is_an_error() {
        // fuzz regressions (nurbs.b_spline_curve_n_lib fuzz00889, fuzz01344): a huge
        // multiplicity inserted knots one at a time without end
        let mut c = cubic();
        let before = c.knots(None).unwrap();
        let r = c.dampen_knot_spacing(0.5, usize::MAX);
        assert!(r.is_err());
        assert_eq!(c.knots(None).unwrap(), before);
    }

    #[test]
    fn copy_source_evidence_observes_actual_knot_fixup() {
        let stable = cubic();
        let (observed, outcome) = stable.copy_with_source();
        assert_eq!(outcome, CopySourceOutcome::Preserved);
        assert!(observed.same_definition(&stable.copy()));

        let mut near_knots = cubic();
        let close = f64::from_bits(0.3_f64.to_bits() + 1);
        near_knots.nurb.as_mut().unwrap().knots_mut()[5] = close;
        let original_knots = near_knots.nurb.as_ref().unwrap().knots().to_vec();
        let plain = near_knots.copy();
        assert!(
            !plain.same_definition(&near_knots),
            "the source has an actual knot fix-up"
        );
        let (observed, outcome) = near_knots.copy_with_source();
        assert_eq!(outcome, CopySourceOutcome::Uncertified);
        assert!(
            observed.same_definition(&plain),
            "metadata leaves the actual copy unchanged"
        );
        assert_eq!(near_knots.nurb.as_ref().unwrap().knots(), original_knots);
    }

    #[test]
    fn source_trim_evidence_reports_the_actual_complementary_knot_spans() {
        let k = Kernel::default();
        let zone = zone_tol_3d(&k, SmallTopoType::NormalSize);
        let requested = f64::from_bits(0.3_f64.to_bits() + 1);
        for (input, expected) in [
            (
                Extent1d::from_min_max(0.0, requested),
                Extent1d::from_min_max(0.0, 0.3),
            ),
            (
                Extent1d::from_min_max(requested, 1.0),
                Extent1d::from_min_max(0.3, 1.0),
            ),
        ] {
            let mut plain = cubic();
            let mut plain_interval = input;
            plain
                .trim_with_zone_tol(&mut plain_interval, TrimMode::Silent, zone)
                .unwrap();
            let mut observed = cubic();
            let mut interval = input;
            let outcome = observed
                .trim_with_zone_tol_observed(&mut interval, TrimMode::Silent, zone)
                .unwrap();
            assert_eq!(outcome, TrimSourceOutcome::Retained(expected));
            assert_eq!(interval, plain_interval);
            assert!(observed.same_definition(&plain));
        }
    }

    #[test]
    fn physical_cleanup_does_not_claim_a_complete_source_trim() {
        let k = Kernel::default();
        let input = Extent1d::from_min_max(0.5 - 3.5e-6, 0.9);
        let zone = zone_tol_3d(&k, SmallTopoType::NormalSize);
        let mut plain = short_span_arc(3);
        let mut plain_interval = input;
        plain
            .trim_with_zone_tol(&mut plain_interval, TrimMode::Silent, zone)
            .unwrap();
        assert_eq!(
            plain.knots(None).unwrap().0,
            vec![input.min(), input.max()],
            "the existing fixture actually removes the interior span"
        );
        let mut observed = short_span_arc(3);
        let mut interval = input;
        let outcome = observed
            .trim_with_zone_tol_observed(&mut interval, TrimMode::Silent, zone)
            .unwrap();
        assert_eq!(outcome, TrimSourceOutcome::Uncertified);
        assert_eq!(interval, plain_interval);
        assert!(observed.same_definition(&plain));

        let mut retained = short_span_arc(3);
        let mut retained_interval = input;
        let outcome = retained
            .trim_with_zone_tol_observed(&mut retained_interval, TrimMode::Silent, 1e-9)
            .unwrap();
        assert_eq!(outcome, TrimSourceOutcome::Retained(input));
        assert_eq!(
            retained.knots(None).unwrap().0,
            vec![input.min(), 0.5, input.max()]
        );
    }

    #[test]
    fn interval_only_is_a_plan_while_no_edit_retains_the_actual_natural_domain() {
        let k = Kernel::default();
        let zone = zone_tol_3d(&k, SmallTopoType::NormalSize);
        let original = cubic();
        let natural = original.natural_interval();
        let mut observed = cubic();
        let mut interval = Extent1d::from_min_max(0.1, 0.9);
        let outcome = observed
            .trim_with_zone_tol_observed(&mut interval, TrimMode::IntervalOnly, zone)
            .unwrap();
        assert_eq!(outcome, TrimSourceOutcome::Uncertified);
        assert!(observed.same_definition(&original));
        let mut whole_request = Extent1d::from_min_max(-1.0, 2.0);
        let outcome = observed
            .trim_with_zone_tol_observed(&mut whole_request, TrimMode::Silent, zone)
            .unwrap();
        assert_eq!(outcome, TrimSourceOutcome::Retained(natural));
        assert!(observed.same_definition(&original));
    }

    #[test]
    fn trim_3d_knot_snap_respects_zone_tolerance_at_large_scale() {
        use crate::curve::ellipse::p2::{Ellipse, EllipseOptions};

        let k = Kernel::default();
        let zone = zone_tol_3d(&k, SmallTopoType::NormalSize);
        let full = Extent1d::from_min_max(0.0, 360.0);

        // Scale-1000 circle (R = 38000, circumference ~ 238761 on [0, 1]):
        // an offset of 2e-5 (2 * zone_tol_3d) lies at dt ~ 8.38e-11, inside the legacy
        // 100 * EFF_ZERO (1e-10 / 2e-10) band. Both complementary trims at `t = dt` and
        // `t = 1 - dt` must preserve the split parameter instead of snapping to 0 or 1.
        let big_r = 38_000.0_f64;
        let big = Ellipse::new_circle(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            full,
            big_r,
            &EllipseOptions::default(),
        )
        .unwrap();
        let dt = 2.0e-5 / (2.0 * core::f64::consts::PI * big_r);
        for split_t in [dt, 1.0 - dt] {
            let mut lo = big.base.clone();
            let mut lo_ivl = Extent1d::from_min_max(0.0, split_t);
            lo.trim_with_zone_tol(&mut lo_ivl, TrimMode::Silent, zone)
                .unwrap();

            let mut hi = big.base.clone();
            let mut hi_ivl = Extent1d::from_min_max(split_t, 1.0);
            hi.trim_with_zone_tol(&mut hi_ivl, TrimMode::Silent, zone)
                .unwrap();

            assert!(
                (lo_ivl.max() - split_t).abs() < 1e-15,
                "lower piece snapped: {lo_ivl:?} vs {split_t}",
            );
            assert!(
                (hi_ivl.min() - split_t).abs() < 1e-15,
                "upper piece snapped: {hi_ivl:?} vs {split_t}",
            );
            let p_orig = big.base.evaluate_point(split_t).unwrap();
            let p_lo = lo.evaluate_point(lo_ivl.max()).unwrap();
            let p_hi = hi.evaluate_point(hi_ivl.min()).unwrap();
            assert!(
                p_lo.distance(p_hi) < 1e-10,
                "split ends diverged: {p_lo:?} vs {p_hi:?}"
            );
            assert!(
                p_lo.distance(p_orig) < 1e-10,
                "split end moved off original curve: {p_lo:?} vs {p_orig:?}"
            );
            // At t = 0 on a 4-quadrant rational circle (w = 1/sqrt(2) on [0, 1/4]),
            // |C'(0)| = 4*sqrt(2)*R, so arc length at dt is 4*sqrt(2)*R*dt > zone.
            assert!(
                p_lo.distance(Point3::new(big_r, 0.0, 0.0)) > zone,
                "split point collapsed onto seam vertex: {p_lo:?}"
            );
        }

        // Scale-1 control (R = 38): dt = 5e-11 is only ~1.2e-8 in 3D (<< zone_tol_3d / 100),
        // so the legacy 100 * EFF_ZERO knot snap still pulls [5e-11, 1] cleanly onto 0.0.
        let small = Ellipse::new_circle(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            full,
            38.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        let mut small_hi = small.base.clone();
        let mut small_ivl = Extent1d::from_min_max(5e-11, 1.0);
        small_hi
            .trim_with_zone_tol(&mut small_ivl, TrimMode::Silent, zone)
            .unwrap();
        assert_eq!(small_hi.natural_interval().min(), 0.0);
    }

    #[test]
    fn trim_3d_knot_snap_floor_matches_copy_merge_threshold() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;

        let k = Kernel::default();
        let zone = zone_tol_3d(&k, SmallTopoType::NormalSize);
        let nl = NlCurve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, 1.0),
                CPoint::new(1.0, 0.0, 0.0, 1.0),
                CPoint::new(2.0, 0.0, 0.0, 1.0),
                CPoint::new(10.0, 0.0, 0.0, 1.0),
            ],
            1,
            vec![0.0, 0.0, 0.5 - 1e-8, 0.5, 1.0, 1.0],
        )
        .unwrap();
        let mut trimmed = BSplineCurve::from_nurb(nl, 3, false);
        let mut ivl = Extent1d::from_min_max(0.5 - 1.75e-12, 1.0);
        trimmed
            .trim_with_zone_tol(&mut ivl, TrimMode::Silent, zone)
            .unwrap();

        let copied = trimmed.copy();
        let nat = trimmed.natural_interval();
        assert_eq!(copied.natural_interval(), nat);
        for frac in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let t = nat.evaluate(frac);
            let p_trim = trimmed.evaluate_point(t).unwrap();
            let p_copy = copied.evaluate_point(t).unwrap();
            assert!(
                p_trim.distance(p_copy) < zone,
                "copy drifted from trim at frac={frac} (t={t}): {p_trim:?} vs {p_copy:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
