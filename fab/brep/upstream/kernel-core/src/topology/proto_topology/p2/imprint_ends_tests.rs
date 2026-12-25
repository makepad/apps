
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)] // test helpers
    use super::*;

    /// #3062: the certified bound of a span off two planes is its distance from them, to
    /// rounding, for a line; for a quarter circle at least that, and at most that over cos² 45°.
    #[test]
    fn a_span_is_bounded_off_its_surfaces() {
        use crate::surface::plane::p1::Plane;
        use crate::surface::surface::Surface;
        let plane =
            |z: f64, n: Vec3| Surface::from(Plane::from_normal(Point3::new(0.0, 0.0, z), n));
        let (z, y) = (Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0));
        let end = Point3::new(4.0, 0.0, 0.0);
        let line = Curve::from(BSplineCurve::create_line_segment(3, Point3::ZERO, end).unwrap());
        let ivl = line.natural_interval();
        let (a, b) = (ivl.evaluate(0.25), ivl.evaluate(0.75));
        let on = span_off_surfaces(&line, a, b, [&plane(0.0, z), &plane(0.0, y)]).unwrap();
        assert!(on <= 1e-14, "{on:e}");
        let off = span_off_surfaces(&line, a, b, [&plane(1e-3, z), &plane(0.0, y)]).unwrap();
        assert!((off - 1e-3).abs() <= 1e-15, "{off:e}");
        let arc = crate::primitive::api_curves::create_arc(Point3::ZERO, 2.0, 0.0, 90.0).unwrap();
        let arc = Curve::from(arc);
        let ivl = arc.natural_interval();
        let (a, b) = (ivl.evaluate(0.1), ivl.evaluate(0.6));
        let on = span_off_surfaces(&arc, a, b, [&plane(0.0, z), &plane(0.0, z)]).unwrap();
        assert!(on <= 1e-14, "{on:e}");
        let off = span_off_surfaces(&arc, a, b, [&plane(-2e-4, z), &plane(0.0, z)]).unwrap();
        assert!((2e-4..=4e-4 * (1.0 + 1e-12)).contains(&off), "{off:e}");
    }

    /// #20691: a circle `d` off a cylinder, a sphere or a 45° cone of radius 2 radially is
    /// bounded off it by its distance, `d` (`d / sqrt 2` for the cone), not twice that: the
    /// quadric's `f` is `(r + d)^2 - r^2`, about `2 r d`, which the bound took over `r`.
    /// The groove of an M1 thread on a chamfered boss meets the chamfer's cone in a circle
    /// on its root cylinder, continued 2.9e-6 to its vertex, and the doubled bound, 5.9e-6,
    /// refused it against its tolerance 5e-6.
    #[test]
    fn a_span_off_a_quadric_is_bounded_by_its_distance() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::p1::Cone;
        use crate::surface::sphere::Sphere;
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        let frame = Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y);
        let (r, d) = (2.0, 1e-4);
        let arc = crate::primitive::api_curves::create_arc(Point3::ZERO, r + d, 0.0, 90.0).unwrap();
        let arc = Curve::from(arc);
        let ivl = arc.natural_interval();
        let (a, b) = (ivl.evaluate(0.1), ivl.evaluate(0.12));
        let cylinder = Surface::from(Cone::create_canonical_cylinder(&k, &frame, r).unwrap());
        let sphere = Surface::from(Sphere::create_canonical(&k, &frame, r).unwrap());
        let cone = Surface::from(
            Cone::create_canonical_with_semi_angle(&k, &frame, r, 45.0, Some(1.0), false, false)
                .unwrap(),
        );
        for (surface, off) in [(&cylinder, d), (&sphere, d), (&cone, d / 2.0_f64.sqrt())] {
            let bound = span_off_surfaces(&arc, a, b, [surface, surface]).unwrap();
            // at least the distance; above it only by the hull of the span's Bernstein
            // coefficients (2% here), well under the doubled bound
            assert!((off..=off * 1.05).contains(&bound), "{bound:e} for {off:e}");
        }
    }

    /// #20854: where `r^2 - f` is near zero the bound still encloses every `d` with
    /// `|d^2 - r^2| <= f`: at `r = 1.2`, `f = 1.4399999999999997` that includes
    /// `d = 1.3e-8` (`r^2 - d^2 <= f` exactly, on these doubles), `|d - r| = 1.199999987`,
    /// which the discriminant rounded to `2.2e-16` (exactly `1.69e-16`) put over the bound,
    /// `1.1999999851`. Far from that limit, at the M1 groove's root circle (`r = 0.36468`,
    /// 2.94e-6 off), it is the closed form `r - sqrt(r^2 - f)` to rounding.
    #[test]
    fn the_radial_bound_encloses_its_distance_near_its_limit() {
        let (r, f, d) = (1.2_f64, 1.439_999_999_999_999_7_f64, 1.3e-8_f64);
        assert!((d * d - r * r).abs() <= f);
        let (bound, _) = radial_off(f, r);
        assert!(bound >= r - d, "{bound} under {}", r - d);
        let (r, off) = (0.364_683_530_658_681_5_f64, 2.94e-6_f64);
        let f = (r + off) * (r + off) - r * r;
        let (bound, near) = radial_off(f, r);
        let exact = r - (r * r - f).sqrt();
        assert!(near && bound >= off, "{bound:e}");
        assert!(
            (bound - exact).abs() <= 1e-9 * exact,
            "{bound:e} for {exact:e}"
        );
    }

    /// A clamped cubic with three spans (inner knots 1 and 2) over `[0, 3]`.
    fn cubic() -> Curve {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
            Point3::new(2.5, 1.0, 1.0),
            Point3::new(3.0, -1.0, 0.5),
            Point3::new(4.5, 0.5, -1.0),
            Point3::new(5.0, 2.0, 0.0),
        ];
        let c = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 3,
            control_points: &pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 1, 1, 4],
            knots: &[0.0, 1.0, 2.0, 3.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        Curve::from(c)
    }

    /// The continued curve is the same over the old interval and carries the end span's
    /// polynomial beyond it: its value there is the Taylor polynomial of the old end
    /// (exact for a cubic), at either end (WR-453).
    #[test]
    fn extended_curve_continues_the_end_span_polynomial() {
        let k = Kernel::default();
        let old = cubic();
        let h = 0.04;
        for at_end in [true, false] {
            let (end, new_end) = if at_end { (3.0, 3.0 + h) } else { (0.0, -h) };
            let new = extended_curve(&k, &old, at_end, new_end).unwrap();
            assert_eq!(
                new.natural_interval().max(),
                if at_end { new_end } else { 3.0 }
            );
            assert_eq!(
                new.natural_interval().min(),
                if at_end { 0.0 } else { new_end }
            );
            for t in [0.0, 0.4, 1.0, 1.7, 2.5, 3.0] {
                let (a, b) = (
                    old.evaluate_point(&k, t).unwrap(),
                    new.evaluate_point(&k, t).unwrap(),
                );
                assert!(a.distance(b) < 1e-12, "t = {t}: {a:?} vs {b:?}");
            }
            let d = old.evaluate(&k, end, 3, at_end, false).unwrap();
            let dt = new_end - end;
            let taylor = d[0] + d[1] * dt + d[2] * (dt * dt / 2.0) + d[3] * (dt * dt * dt / 6.0);
            let got = new.evaluate_point(&k, new_end).unwrap();
            assert!(got.distance(taylor) < 1e-12, "{got:?} vs {taylor:?}");
        }
        // an end that is not outside the natural interval, and a curve of another kind
        assert!(extended_curve(&k, &old, true, 3.0).is_none());
        assert!(extended_curve(&k, &old, false, 0.5).is_none());
    }

    /// The quarter circle of radius 2 about (1, 1, 0) in the XY plane, from `from` to
    /// `from + 90` degrees (`inside_out`: its NURB runs the other way).
    fn quarter_circle(k: &Kernel, from: f64, inside_out: bool) -> Curve {
        let e = crate::curve::ellipse::Ellipse::new_circle(
            k,
            Point3::new(1.0, 1.0, 0.0),
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(from, from + 90.0),
            2.0,
            &crate::curve::ellipse::EllipseOptions {
                inside_out,
                ..Default::default()
            },
        )
        .unwrap();
        Curve::from(e)
    }

    /// WR-601 (bec8a0b): a circle continued past either end of its NURB stays a circle
    /// of the same frame and radius, its angular domain carried on to the new end, over
    /// the continued NURB's parameter.
    #[test]
    fn wr601_continued_circle_stays_a_circle() {
        for inside_out in [false, true] {
            for at_end in [true, false] {
                let k = Kernel::default();
                let old = quarter_circle(&k, 10.0, inside_out);
                let nat = old.natural_interval();
                let h = 0.01 * nat.length();
                let new_end = if at_end { nat.max() + h } else { nat.min() - h };
                let new = extended_curve(&k, &old, at_end, new_end)
                    .unwrap_or_else(|| panic!("inside_out {inside_out} at_end {at_end}"));
                let CurveKind::Ellipse(e) = new.kind() else {
                    panic!("not a circle: {}", new.class_string());
                };
                assert!(e.is_circle_class());
                assert_eq!(e.x_radius(), 2.0);
                assert_eq!(e.inside_out(), inside_out);
                let dom = e.step_interval();
                // The NURB end continued is the angular max unless the circle runs
                // inside out.
                if at_end == inside_out {
                    assert!(dom.min() < 10.0, "{dom:?}");
                    assert_eq!(dom.max(), 100.0);
                } else {
                    assert_eq!(dom.min(), 10.0);
                    assert!(dom.max() > 100.0, "{dom:?}");
                }
                let new_nat = new.natural_interval();
                assert!(are_same(
                    if at_end { new_nat.max() } else { new_nat.min() },
                    new_end
                ));
                // On the circle, and the old curve over the old interval.
                for i in 0..=10 {
                    let t = new_nat.evaluate(f64::from(i) / 10.0);
                    let p = new.evaluate_point(&k, t).unwrap();
                    let r = p.distance(Point3::new(1.0, 1.0, 0.0));
                    assert!((r - 2.0).abs() < 1e-12, "t = {t}: r = {r}");
                }
                for i in 0..=10 {
                    let t = nat.evaluate(f64::from(i) / 10.0);
                    let (a, b) = (
                        old.evaluate_point(&k, t).unwrap(),
                        new.evaluate_point(&k, t).unwrap(),
                    );
                    assert!(a.distance(b) < 1e-12, "t = {t}: {a:?} vs {b:?}");
                }
            }
        }
    }

    /// WR-601: a circle from 0 degrees continued back past 0 would leave its maximum
    /// analytic domain `[0, 360]`, so it is not continued, as in the fork.
    #[test]
    fn wr601_circle_not_continued_out_of_its_analytic_domain() {
        let k = Kernel::default();
        let old = quarter_circle(&k, 0.0, false);
        let nat = old.natural_interval();
        assert!(extended_curve(&k, &old, false, nat.min() - 0.01 * nat.length()).is_none());
        assert!(extended_curve(&k, &old, true, nat.max() + 0.01 * nat.length()).is_some());
    }

    /// WR-601: a continued ellipse stays an ellipse of the same radii.
    #[test]
    fn wr601_continued_ellipse_stays_an_ellipse() {
        let k = Kernel::default();
        let old = Curve::from(
            crate::curve::ellipse::Ellipse::new(
                &k,
                Point3::new(0.0, 0.0, 1.0),
                Vec3::X,
                Vec3::Z,
                Extent1d::from_min_max(-30.0, 60.0),
                3.0,
                1.5,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap(),
        );
        let nat = old.natural_interval();
        let new_end = nat.max() + 0.02 * nat.length();
        let new = extended_curve(&k, &old, true, new_end).unwrap();
        let CurveKind::Ellipse(e) = new.kind() else {
            panic!("not an ellipse: {}", new.class_string());
        };
        assert!(!e.is_circle_class());
        assert_eq!((e.x_radius(), e.y_radius()), (3.0, 1.5));
        assert_eq!(e.step_interval().min(), -30.0);
        assert!(e.step_interval().max() > 60.0);
        let p = new.evaluate_point(&k, new_end).unwrap();
        let (x, z) = (p.x / 3.0, (p.z - 1.0) / 1.5);
        assert!((x * x + z * z - 1.0).abs() < 1e-12, "{p:?}");
    }

    /// WR-601: a continued line stays a line over the continued interval, in 3D and as
    /// a 2D UV curve.
    #[test]
    fn wr601_continued_line_stays_a_line() {
        for dim in [3, 2] {
            let k = Kernel::default();
            let (a, b) = (Point3::new(1.0, 2.0, 0.0), Point3::new(4.0, -2.0, 0.0));
            let old = Curve::from(crate::curve::line::Line::from_points(a, b, dim));
            let nat = old.natural_interval();
            let new_end = nat.min() - 0.03 * nat.length();
            let new = extended_curve(&k, &old, false, new_end).unwrap();
            let CurveKind::Line(line) = new.kind() else {
                panic!("not a line: {}", new.class_string());
            };
            assert_eq!(line.dim(), dim);
            let new_nat = new.natural_interval();
            assert!(are_same(new_nat.min(), new_end) && are_same(new_nat.max(), nat.max()));
            let start = new.evaluate_point(&k, new_end).unwrap();
            let want = a + (b - a) * ((new_end - nat.min()) / nat.length());
            assert!(start.distance(want) < 1e-12, "{start:?} vs {want:?}");
        }
    }

    #[test]
    fn ieee_remainder_matches_c() {
        assert_eq!(ieee_remainder(190.0, 360.0), -170.0);
        assert_eq!(ieee_remainder(-190.0, 360.0), 170.0);
        assert_eq!(ieee_remainder(180.0, 360.0), 180.0);
        assert_eq!(ieee_remainder(540.0, 360.0), -180.0);
        assert_eq!(ieee_remainder(-180.0, 360.0), -180.0);
        assert_eq!(ieee_remainder(5.0, 360.0), 5.0);
        assert_eq!(ieee_remainder(-0.0, 360.0).to_bits(), (-0.0_f64).to_bits());
    }

    #[test]
    fn curve_with_end_point_tapered_avoids_cusp_and_bounds_move() {
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        let k = Kernel::default();
        // Chord-length-spaced knots matching an SSI curve (unit speed along y) with fine
        // spans near y = 0 followed by longer spans up to y = 10: shifting only `pts[0]`
        // perpendicular by 2e-5 bends the first leg sideways into a cusp (#29959).
        let span_ends = [
            0.0, 4.5e-5, 1.2e-4, 3.0e-4, 8.0e-4, 2.0e-3, 5.0e-3, 1.5e-2, 0.05, 0.2, 1.0, 3.0, 6.0,
            10.0,
        ];
        let degree = 3usize;
        let mut knots = Vec::with_capacity(span_ends.len());
        let mut mults = Vec::with_capacity(span_ends.len());
        for (i, &t) in span_ends.iter().enumerate() {
            knots.push(t);
            mults.push(if i == 0 || i + 1 == span_ends.len() {
                degree + 1
            } else {
                1
            });
        }
        // Build the expanded knot vector to place control points at their Greville
        // abscissae so the source curve is an exact unit-speed straight line y(t) = t.
        let mut full_knots = Vec::new();
        for (&kv, &m) in knots.iter().zip(&mults) {
            for _ in 0..m {
                full_knots.push(kv);
            }
        }
        let n = full_knots.len() - degree - 1;
        let pts: Vec<Vec3> = (0..n)
            .map(|i| {
                let g: f64 = full_knots[i + 1..=i + degree].iter().sum::<f64>() / degree as f64;
                Vec3::new(2e-5, g, 10.0)
            })
            .collect();
        let src = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree,
            control_points: &pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &mults,
            knots: &knots,
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let mut src_asserts = AssertArray::new();
        assert!(
            src.assert_valid(&k, Some(&mut src_asserts), true, ObjectKey(0))
                .unwrap(),
            "source curve must start valid: {src_asserts:?}"
        );
        let curve = Curve::from(src);
        let target = Vec3::new(0.0, 0.0, 10.0);
        let gap = target.distance(pts[0]);

        let tapered = curve_with_end_point_tapered(&curve, false, target).unwrap();
        let CurveKind::BSpline(bs) = tapered.kind() else {
            panic!("expected BSplineCurve");
        };
        let (tapered_pts, _) = bs.control_polygon().unwrap();
        assert_eq!(tapered_pts[0], target);
        assert_eq!(tapered_pts[n - 1], pts[n - 1]);
        assert_eq!(tapered_pts[n - 2], pts[n - 2]);

        // Partition-of-unity bound: every point moves by at most `gap`.
        for step in 0..=200 {
            let t = 10.0 * (f64::from(step) / 200.0);
            let a = curve.evaluate_point(&k, t).unwrap();
            let b = tapered.evaluate_point(&k, t).unwrap();
            assert!(
                a.distance(b) <= gap + 1e-15,
                "t={t}: move {} exceeded gap {gap}",
                a.distance(b)
            );
        }

        // Tapered curve passes BSplineCurve::assert_valid (Test #14 Bad CurveCusp),
        // whereas moving only the end control point fails it.
        let mut tapered_asserts = AssertArray::new();
        assert!(
            bs.assert_valid(&k, Some(&mut tapered_asserts), true, ObjectKey(1))
                .unwrap(),
            "tapered curve failed assert_valid: {tapered_asserts:?}"
        );

        let mut single_pts = pts;
        single_pts[0] = target;
        let single = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree,
            control_points: &single_pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &mults,
            knots: &knots,
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let mut single_asserts = AssertArray::new();
        assert!(
            !single
                .assert_valid(&k, Some(&mut single_asserts), true, ObjectKey(2))
                .unwrap(),
            "single-point shift should fail assert_valid with Bad CurveCusp"
        );
    }

    #[test]
    fn uv_curve_with_end_point_straightens_pole_dog_leg() {
        let mut k = Kernel::default();
        let ball =
            crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let sphere = ball
            .faces()
            .ids()
            .find_map(|f| ball.face(f).ok()?.surface.clone())
            .unwrap();
        let dom = sphere.natural_uv_domain_with_nurb(&k).unwrap();
        // Exact intersector-form Hermite span with a pole dog-leg at v = 0 (#29959, g = +1e-6).
        let pts = [
            Vec3::new(0.249_998_574, 3.5e-8, 0.0),
            Vec3::new(0.249_998_596, 3.758e-5, 0.0),
            Vec3::new(0.249_888_589, 7.530e-5, 0.0),
            Vec3::new(0.249_888_205, 1.130e-4, 0.0),
            Vec3::new(0.249_887_800, 1.500e-4, 0.0),
            Vec3::new(0.249_887_400, 1.900e-4, 0.0),
            Vec3::new(0.249_887_000, 2.300e-4, 0.0),
        ];
        let uv_src = BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 3,
            control_points: &pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 3, 4],
            knots: &[0.0, 0.5, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let uv_curve = Curve::from(uv_src);
        let interval = uv_curve.natural_interval();
        // Matching 3D curve on the sphere with its start snapped to the pole.
        let sample_ts: Vec<f64> = (0..=16).map(|i| f64::from(i) / 16.0).collect();
        let mut sample_3d: Vec<Point3> = sample_ts
            .iter()
            .map(|&t| {
                let uv = uv_curve.evaluate_point(&k, t).unwrap();
                sphere.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap()
            })
            .collect();
        sample_3d[0] = sphere
            .evaluate_point(&k, Point2::new(pts[0].x, dom.min().y))
            .unwrap();
        let curve_3d = Curve::from(
            BSplineCurve::interpolate_points(
                &sample_3d,
                Some(&sample_ts),
                3,
                None,
                None,
                false,
                crate::nurbs::crv_fit::p1::ParamMethod::ChordLength,
            )
            .unwrap(),
        );
        let moved = uv_curve_with_end_point(
            &k,
            &sphere,
            &dom,
            &curve_3d,
            interval,
            &uv_curve,
            false,
            Vec3::new(pts[0].x, dom.min().y, 0.0),
            Some(SS_VMIN),
            1e-5,
        )
        .unwrap()
        .unwrap();
        let CurveKind::BSpline(bs) = moved.kind() else {
            panic!("expected BSplineCurve");
        };
        let (out_pts, _) = bs.control_polygon().unwrap();
        assert_eq!(out_pts[0].y, dom.min().y);
        assert!(!crate::geom::geom_utility::p1::is_dog_leg(
            Point2::new(out_pts[0].x, out_pts[0].y),
            Point2::new(out_pts[1].x, out_pts[1].y),
            Point2::new(out_pts[2].x, out_pts[2].y),
            Point2::new(out_pts[3].x, out_pts[3].y),
            35.0,
            45.0,
        ));

        // Counterexample where the two pole-adjacent controls have a tiny 3D chord (well
        // inside tolerance), yet straightening shifts the mid-span longitude off the 3D
        // curve by far more than `edge_tol`. The whole-span check must refuse straightening
        // and leave the interior control untouched.
        let bad_pts = [
            Vec3::new(0.25, dom.min().y + 1e-9, 0.0),
            Vec3::new(0.25, dom.min().y + 2e-9, 0.0),
            Vec3::new(0.75, dom.min().y + 0.15, 0.0),
            Vec3::new(0.75, dom.min().y + 0.30, 0.0),
        ];
        let bad_uv = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 2,
                degree: 3,
                control_points: &bad_pts,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[4, 4],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let bad_3d_pts: Vec<Point3> = sample_ts
            .iter()
            .map(|&t| {
                let uv = bad_uv.evaluate_point(&k, t).unwrap();
                sphere.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap()
            })
            .collect();
        let bad_3d = Curve::from(
            BSplineCurve::interpolate_points(
                &bad_3d_pts,
                Some(&sample_ts),
                3,
                None,
                None,
                false,
                crate::nurbs::crv_fit::p1::ParamMethod::ChordLength,
            )
            .unwrap(),
        );
        let kept = uv_curve_with_end_point(
            &k,
            &sphere,
            &dom,
            &bad_3d,
            bad_uv.natural_interval(),
            &bad_uv,
            false,
            Vec3::new(bad_pts[0].x, dom.min().y, 0.0),
            Some(SS_VMIN),
            1e-5,
        )
        .unwrap()
        .unwrap();
        let CurveKind::BSpline(kept_bs) = kept.kind() else {
            panic!("expected BSplineCurve");
        };
        let (kept_pts, _) = kept_bs.control_polygon().unwrap();
        assert_eq!(kept_pts[0].y, dom.min().y);
        assert!(
            (kept_pts[1].x - 0.25).abs() < 1e-12,
            "straightening that drifts mid-span off 3D curve must be refused; got u1={}",
            kept_pts[1].x
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
