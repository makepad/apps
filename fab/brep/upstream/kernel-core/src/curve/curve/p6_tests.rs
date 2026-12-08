
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::math::det;

    /// A full circle of radius 2 in the XY plane (rational quadratic B-spline).
    fn circle_of_radius_two(start_deg: f64, end_deg: f64) -> Curve {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::NurbCircleParam;
        Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::IDENTITY,
                2.0,
                start_deg,
                end_deg,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        )
    }

    /// The reuse path itself (PR #224): an end point drop answered from a cache slot an
    /// earlier drop filled gives exactly the result of a fresh slot for that drop alone
    /// (no reuse at all), and lands where it should. Points on and just off the circle
    /// at 48 angles, so the global solve runs on the pre-filled slot.
    #[test]
    fn issue_2009_unboxable_curve_is_not_shown_planar() {
        // tangency-labs/smlib 8311f8e (SmCurve::IsPlanar, CalculateBoundingBox): a
        // curve that cannot be boxed is not shown planar; the box passes on its
        // evaluations. Upstream reads the default box, which is planar.
        let c = Curve::from(BSplineCurve::new(3));
        let on = Kernel::default();
        assert!(!c.is_planar(&on, EFF_ZERO).unwrap().is_planar);
    }

    /// The certified box of a circle (as a B-spline and as the circle kind) over an interval
    /// inside one quarter is the box of the piece over that interval: it holds the piece,
    /// stays out of the quarter's far corner, and shrinks with the interval. Over the whole
    /// curve it is the spans' box, bit for bit.
    #[test]
    fn a_certified_box_shrinks_with_its_interval_inside_a_span() {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;

        let k = Kernel::default();
        let frame = Axis2Placement::IDENTITY;
        let circle = Ellipse::create_canonical_circle(&k, &frame, 2.0, None, None).unwrap();
        for c in [circle_of_radius_two(0.0, 360.0), Curve::from(circle)] {
            let natural = c.natural_interval();
            let req = BoundingBoxRequest {
                normal: true,
                pseudo: false,
                polar: false,
            };
            let spans = c.b_spline_base().unwrap();
            let whole = c.certified_bounding_box(&k, &natural).unwrap().unwrap();
            let before = spans.calculate_bounding_box(&natural, req).unwrap().normal;
            assert_eq!(Some(whole), before);
            assert!(whole.contains_point(Vec3::new(2.0, 2.0, 0.0), 0.0));

            // from 9 to 18 degrees, inside the first quarter
            let quarter = natural.length() / 4.0;
            let (lo, hi) = (natural.min() + 0.1 * quarter, natural.min() + 0.2 * quarter);
            let mut cell = Extent1d::from_min_max(lo, hi);
            let in_span = spans.calculate_bounding_box(&cell, req).unwrap().normal;
            assert!(in_span
                .unwrap()
                .contains_point(Vec3::new(2.0, 2.0, 0.0), 0.0));
            let mut last = f64::INFINITY;
            for _ in 0..12 {
                let bx = c.certified_bounding_box(&k, &cell).unwrap().unwrap();
                for i in 0..=8 {
                    let t = cell.min() + cell.length() * f64::from(i) / 8.0;
                    let p = c.evaluate_point(&k, t).unwrap();
                    assert!(bx.contains_point(p, 1e-13), "cell {cell:?} p={p:?}");
                }
                assert!(bx.is_contained_by(&whole, 0.0), "cell {cell:?}");
                assert!(!bx.contains_point(Vec3::new(2.0, 2.0, 0.0), 1.0));
                let size = bx.size().length();
                assert!(size < 0.75 * last, "cell {cell:?}: {size} after {last}");
                last = size;
                cell = Extent1d::from_min_max(cell.min(), 0.5 * (cell.min() + cell.max()));
            }
            assert!(last < 1e-3, "{last}");
        }
    }

    #[test]
    fn drop_with_prefilled_cache_slot_matches_fresh_slot_per_drop() {
        let k = Kernel::default();
        let full = circle_of_radius_two(0.0, 360.0);
        let ivl = full.natural_interval();
        let tol = 1e-6;
        let drop_at = |p: Point3, slot: &mut Option<CurveCache<CurveHandle>>| {
            full.drop_point_base_cached(
                &k,
                &ivl,
                p,
                None,
                tol,
                None,
                SolverOperation::Intersect,
                slot,
            )
            .unwrap()
        };

        let mut shared = None;
        let _ = drop_at(Vec3::new(0.0, -2.0, 0.0), &mut shared);
        assert!(shared.is_some());
        for i in 0..48 {
            let a = (f64::from(i) + 0.25) * std::f64::consts::TAU / 48.0;
            let on = Vec3::new(2.0 * det::cos(a), 2.0 * det::sin(a), 0.0);
            for r in [2.0, 2.0 + 0.5 * tol] {
                let p = Vec3::new(r * det::cos(a), r * det::sin(a), 0.0);
                let fresh = drop_at(p, &mut None);
                let reused = drop_at(p, &mut shared);
                // `Debug` prints every float exactly: equal strings are equal bits
                assert_eq!(format!("{fresh:?}"), format!("{reused:?}"), "angle {a}");
                assert!(
                    reused.success && reused.distance < tol,
                    "angle {a}: {reused:?}"
                );
                let q = full.evaluate_point(&k, reused.parameter).unwrap();
                assert!(q.distance(on) < tol, "angle {a}: {q:?}");
            }
        }
    }

    /// A closed curve is split in three (recursively) and every end drop of the check
    /// reuses one cache slot per curve (PR #224): checking again with the slots the
    /// first check filled gives the same result, which covers exactly the upper half of
    /// the circle.
    #[test]
    fn coincidence_with_prefilled_cache_slots_finds_the_half_circle() {
        use crate::surface::surface::p4::NoObject;

        let k = Kernel::default();
        let full = circle_of_radius_two(0.0, 360.0);
        let half = circle_of_radius_two(0.0, 180.0);
        let (ivl, other_ivl) = (full.natural_interval(), half.natural_interval());
        let tol = 1e-6;
        let objects = [None::<NoObject>, None];
        assert!(full.is_split_needed(&k, &ivl, tol).unwrap());

        let mut caches = [None, None];
        let mut check = || {
            full.global_coincidence_checker_at(
                &k,
                &ivl,
                &half,
                &other_ivl,
                tol,
                false,
                objects,
                0,
                &mut caches,
                &mut 0,
            )
            .unwrap()
        };
        let filling = check();
        let prefilled = check();
        assert!(caches.iter().all(Option::is_some));
        assert_eq!(format!("{filling:?}"), format!("{prefilled:?}"));

        // every solution end is a point of the upper half on both curves, and the
        // solutions' angular spans cover [0, pi] without a gap
        assert!(!prefilled.solutions.is_empty());
        let mut spans = Vec::new();
        for s in &prefilled.solutions {
            let mut angles = [0.0; 2];
            for (angle, e) in angles.iter_mut().zip([&s.start, &s.end]) {
                let p = full.evaluate_point(&k, e.param(0).unwrap()).unwrap();
                let q = half.evaluate_point(&k, e.param(1).unwrap()).unwrap();
                assert!(p.distance(q) < tol, "{p:?} vs {q:?}");
                assert!(p.y > -tol && (p.length() - 2.0).abs() < tol, "{p:?}");
                *angle = det::atan2(p.y.max(0.0), p.x);
            }
            let [a, b] = angles;
            spans.push((a.min(b), a.max(b)));
        }
        spans.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut covered = 0.0_f64;
        for &(lo, hi) in &spans {
            assert!(lo <= covered + tol, "gap before {lo} in {spans:?}");
            covered = covered.max(hi);
        }
        assert!(covered >= std::f64::consts::PI - tol, "{spans:?}");
    }

    fn quarter_line() -> Curve {
        let c = BSplineCurve::create_line_segment(
            3,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        )
        .unwrap();
        Curve::from(c)
    }

    fn hermite() -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            3,
        ))
    }

    #[test]
    fn planar_line_and_hermite() {
        assert!(
            quarter_line()
                .is_planar(&Kernel::default(), EFF_ZERO)
                .unwrap()
                .is_planar
        );
        assert!(
            hermite()
                .is_planar(&Kernel::default(), EFF_ZERO)
                .unwrap()
                .is_planar
        );
    }

    #[test]
    fn drop_point_with_guess() {
        let c = quarter_line();
        let ivl = c.natural_interval();
        let d = c
            .drop_point(
                &Kernel::default(),
                &ivl,
                Vec3::new(1.0, 1.0, 0.0),
                None,
                1e-3,
                Some(0.5),
                SolverOperation::Minimize,
            )
            .unwrap();
        assert!(d.success);
        assert!((d.distance - 1.0).abs() < 1e-9);
    }

    #[test]
    fn drop_point_without_guess_uses_the_global_solve() {
        let c = quarter_line();
        let ivl = c.natural_interval();
        let d = c
            .drop_point(
                &Kernel::default(),
                &ivl,
                Vec3::new(1.0, 1.0, 0.0),
                None,
                1e-3,
                None,
                SolverOperation::Minimize,
            )
            .unwrap();
        assert!(d.success);
        assert!((d.distance - 1.0).abs() < 1e-9);
    }

    #[test]
    fn same_curve_has_no_gap() {
        let c = quarter_line();
        let ivl = c.natural_interval();
        let g = c
            .curve_max_distance_between(&Kernel::default(), &ivl, &c, ivl.min(), ivl.max(), 5, None)
            .unwrap();
        assert_eq!(g.distance, 0.0);
        assert_eq!(g.incorrect_dir, None);
    }

    #[test]
    fn coincident_lines_simple() {
        let a = quarter_line();
        let b = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let sols = a
            .simple_coincidence_checker::<u8>(
                &Kernel::default(),
                &a.natural_interval(),
                &b,
                &b.natural_interval(),
                1e-6,
                None,
                None,
                [Some(0), Some(1)],
            )
            .unwrap();
        assert_eq!(sols.len(), 1);
        assert_eq!(sols[0].solution_type, SolutionType::RangeOfValues);
    }

    #[test]
    fn surface_deformation_edits_uv_and_honors_opposite_orientation() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        let surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)));
        for derived in [false, true] {
            for orientation in [None, Some(OrientType::Same), Some(OrientType::Opposite)] {
                let uv = Curve::from(
                    BSplineCurve::create_line_segment(
                        2,
                        Vec3::new(0.0, 0.0, 0.0),
                        Vec3::new(1.0, 0.0, 0.0),
                    )
                    .unwrap(),
                );
                let uv = if derived {
                    Curve::from(crate::curve::line::Line::from_points(
                        Vec3::ZERO,
                        Vec3::new(1.0, 0.0, 0.0),
                        2,
                    ))
                } else {
                    uv
                };
                let mut curve = Curve::from(
                    CrvOnSurf::new(&k, uv, surface.clone_for_evaluation().unwrap(), None, 0)
                        .unwrap(),
                );
                let start_uv = crate::math::Vec2::new(0.25, 0.5);
                let end_uv = crate::math::Vec2::new(0.75, 0.5);
                let start = surface.evaluate_point(&k, start_uv).unwrap();
                let end = surface.evaluate_point(&k, end_uv).unwrap();
                let replacement = curve
                    .deform_to_end_point_targets_on_surface(
                        &k,
                        Some(start),
                        Some(end),
                        true,
                        None,
                        InValueType::Unconstrained,
                        None,
                        InValueType::Unconstrained,
                        Some((&surface, orientation)),
                    )
                    .unwrap();
                assert!(replacement.is_none());
                let CurveKind::CrvOnSurf(result) = curve.kind() else {
                    panic!("changed curve kind")
                };
                assert!(matches!(result.uv_curve().kind(), CurveKind::BSpline(_)));
                let ends = result.uv_curve().ends(&k).unwrap();
                let (expected_start, expected_end) = if orientation == Some(OrientType::Opposite) {
                    (end_uv, start_uv)
                } else {
                    (start_uv, end_uv)
                };
                assert!((ends.start.x - expected_start.x).abs() < 1e-12);
                assert!((ends.start.y - expected_start.y).abs() < 1e-12);
                assert!((ends.end.x - expected_end.x).abs() < 1e-12);
                assert!((ends.end.y - expected_end.y).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn deform_hermite_without_slot_is_invalid() {
        let mut c = hermite();
        let k = Kernel::default();
        let e = c
            .deform_to_end_point_targets(
                &k,
                Some(Vec3::new(0.0, 1.0, 0.0)),
                None,
                false,
                None,
                InValueType::Same,
                None,
                InValueType::Same,
            )
            .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));
    }

    #[test]
    fn wr36_curve_max_distance_single_sample_hermite_midpoint() {
        let on = Kernel::default();

        // `P(t) = (t, 0, 0)` on `[0, 1]` as a cubic Hermite (not degree 1, and not an
        // unborrowed B-spline, so failed local solves do not fall back to global solve).
        let base = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        // `Q(t) = (t, 0, 2t(1 - t))`: agrees at the ends, peaks at `Q(0.5) = (0.5, 0, 0.5)`.
        let arch = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, -2.0),
            3,
        ));
        // `S(t) = (t, 0, 3)`: constant gap of `3.0` everywhere.
        let shifted = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let ivl = Extent1d::from_min_max(0.0, 1.0);

        // `per = 0.5` evaluates the midpoint gap for both orientations.
        for (start, end) in [(0.0, 1.0), (1.0, 0.0)] {
            let arch_on = base
                .curve_max_distance_between(&on, &ivl, &arch, start, end, 1, None)
                .unwrap();
            assert!((arch_on.distance - 0.5).abs() < 1.0e-12, "{arch_on:?}");
            assert!((arch_on.this_t - 0.5).abs() < 1.0e-12, "{arch_on:?}");
            assert!((arch_on.other_t - 0.5).abs() < 1.0e-12, "{arch_on:?}");
            assert_eq!(arch_on.incorrect_dir, Some(false));
        }

        let shifted_on = base
            .curve_max_distance_between(&on, &ivl, &shifted, 0.0, 1.0, 1, None)
            .unwrap();
        assert!(
            (shifted_on.distance - 3.0).abs() < 1.0e-12,
            "{shifted_on:?}"
        );
        assert!((shifted_on.this_t - 0.5).abs() < 1.0e-12, "{shifted_on:?}");
        assert!((shifted_on.other_t - 0.5).abs() < 1.0e-12, "{shifted_on:?}");

        // `max_needed` early-exit triggers at the midpoint (`incorrect_dir: None`).
        let limited_on = base
            .curve_max_distance_between(&on, &ivl, &arch, 0.0, 1.0, 1, Some(0.25))
            .unwrap();
        assert!(
            (limited_on.distance - 0.5).abs() < 1.0e-12,
            "{limited_on:?}"
        );
        assert_eq!(limited_on.incorrect_dir, None);
    }

    #[test]
    fn wr36_curve_max_distance_single_sample_bspline_midpoint() {
        let on = Kernel::default();

        // `base` is an unborrowed degree-1 B-spline `(t, 0, 0)` on `[0, 1]`; `arch` is
        // degree 3 `(t, 0, 2t(1 - t))`, so the line/line override does not apply.
        let base = Curve::from(
            BSplineCurve::create_line_segment(
                3,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            )
            .unwrap(),
        );
        let arch = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, -2.0),
            3,
        ));
        let ivl = Extent1d::from_min_max(0.0, 1.0);

        // Samples the midpoint `0.5` -> gap `0.5`.
        for (start, end) in [(0.0, 1.0), (1.0, 0.0)] {
            let d_on = base
                .curve_max_distance_between(&on, &ivl, &arch, start, end, 1, None)
                .unwrap();
            assert!((d_on.distance - 0.5).abs() < 1.0e-12, "{d_on:?}");
            assert!((d_on.this_t - 0.5).abs() < 1.0e-12, "{d_on:?}");
            assert!((d_on.other_t - 0.5).abs() < 1.0e-12, "{d_on:?}");
        }

        // Sub-interval `[0.0, 0.5]`: midpoint is `0.25`, where `2 * 0.25 * 0.75 = 0.375`.
        let sub = Extent1d::from_min_max(0.0, 0.5);
        let sub_on = base
            .curve_max_distance_between(&on, &sub, &arch, 0.0, 0.5, 1, None)
            .unwrap();
        assert!((sub_on.distance - 0.375).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.this_t - 0.25).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.other_t - 0.25).abs() < 1.0e-12, "{sub_on:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
