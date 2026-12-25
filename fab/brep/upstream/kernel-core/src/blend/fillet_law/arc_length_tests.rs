
    use super::*;

    fn node(t: f64) -> Node {
        // s = t^5 / 5 + t: an exact quintic, reproduced exactly
        let slopes = Slopes {
            ds: t * t * t * t + 1.0,
            dds: 4.0 * t * t * t,
        };
        Node {
            t,
            s: t * t * t * t * t / 5.0 + t,
            left: slopes,
            right: slopes,
        }
    }

    #[test]
    fn hermite_reproduces_a_quintic_and_its_derivatives() {
        let (n0, n1) = (node(0.3), node(1.1));
        for i in 0..=10 {
            let t = 0.3 + 0.08 * f64::from(i);
            let (s, ds, dds) = hermite(n0, n1, t);
            let e = node(t);
            assert!((s - e.s).abs() < 1e-14, "{t}: {s} {}", e.s);
            assert!((ds - e.left.ds).abs() < 1e-13, "{t}: {ds} {}", e.left.ds);
            assert!(
                (dds - e.left.dds).abs() < 1e-12,
                "{t}: {dds} {}",
                e.left.dds
            );
        }
    }

    /// On a half circle of radius 5 (a rational curve), `u` runs with the angle: the share of
    /// the interval `u` has come is the share of the half turn, on the arc and a quarter of
    /// its interval past each end, and `u'` and `u''` are the map's own slopes.
    #[test]
    fn a_half_circle_maps_to_its_angle() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use crate::geom::vector3d::Point3;
        use std::f64::consts::PI;
        let k = Kernel::default();
        let arc = ArcDefinition {
            centre: Point3::new(0.0, 0.0, 6.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            reference: Vec3::new(1.0, 0.0, 0.0),
            radius: 5.0,
            start: -PI / 2.0,
            end: PI / 2.0,
        };
        let ellipse = Ellipse::arc(&k, &arc).unwrap();
        let mut base = ellipse.base().clone();
        base.set_out_of_bounds_enabled(true);
        let curve = Curve::from(ellipse);
        let ivl = curve.natural_interval();
        let map = ArcLengthMap::for_edge(&k, &curve, &ivl, 1.0)
            .unwrap()
            .unwrap();
        let (t0, t1) = (ivl.min(), ivl.max());
        // the curve continued past its ends as its end spans
        let angle = |t: f64| {
            let p = base.evaluate_point(t).unwrap();
            crate::math::det::atan2(p.y, p.x)
        };
        let mut worst: (f64, f64) = (0.0, 0.0);
        for i in 0..=60 {
            let t = t0 + (t1 - t0) * (-0.25 + 1.5 * f64::from(i) / 60.0);
            let share = (map.map(t) - t0) / (t1 - t0);
            let want = (angle(t) + PI / 2.0) / PI;
            if (share - want).abs() > worst.0 {
                worst = ((share - want).abs(), t);
            }
            let h = 1e-5 * (t1 - t0);
            // (finite differences only off the knots, where u'' has two values)
            if [t0, 0.5 * (t0 + t1), t1]
                .iter()
                .any(|&knot| (t - knot).abs() < 2.0 * h)
            {
                continue;
            }
            let [_, du, ddu] = map.values(t);
            let fd = (map.map(t + h) - map.map(t - h)) / (2.0 * h);
            let fdd = (map.map(t + h) - 2.0 * map.map(t) + map.map(t - h)) / (h * h);
            assert!((du - fd).abs() < 1e-7 * (1.0 + du.abs()), "{t}: {du} {fd}");
            assert!(
                (ddu - fdd).abs() < 1e-3 * (1.0 + ddu.abs()),
                "{t}: {ddu} {fdd}"
            );
        }
        assert!(worst.0 < 1e-11, "{worst:?} on [{t0}, {t1}]");
        assert!((map.map(t0) - t0).abs() < 1e-14 && (map.map(t1) - t1).abs() < 1e-12);
    }

    /// A linear law from 1 to 2 along the same half circle, both ways round, read as the
    /// solver reads it: at each point the radius is 1 plus the share of the half turn come
    /// from the law's start, its slope by the parameter that share's, to `1e-11`.
    #[test]
    fn a_linear_law_runs_with_the_angle_of_a_half_circle() {
        use crate::curve::arc::ArcDefinition;
        use crate::curve::ellipse::Ellipse;
        use std::f64::consts::PI;
        let k = Kernel::default();
        let arc = ArcDefinition {
            centre: Point3::new(0.0, 0.0, 6.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            reference: Vec3::new(1.0, 0.0, 0.0),
            radius: 5.0,
            start: -PI / 2.0,
            end: PI / 2.0,
        };
        let ellipse = Ellipse::arc(&k, &arc).unwrap();
        let mut base = ellipse.base().clone();
        base.set_out_of_bounds_enabled(true);
        let curve = Curve::from(ellipse);
        let ivl = curve.natural_interval();
        let (t0, t1) = (ivl.min(), ivl.max());
        // the curve continued past its ends as its end spans
        let angle = |t: f64| {
            let p = base.evaluate_point(t).unwrap();
            crate::math::det::atan2(p.y, p.x)
        };
        for reverse in [false, true] {
            let law = FilletLaw::linear(1.0, 2.0, None);
            // (run on a quarter of the interval past each end: the law continues along the
            // circle)
            let mut along = law
                .along_arc_length(&k, &curve, &ivl, reverse, 0.5)
                .unwrap()
                .unwrap();
            assert_eq!(
                along.corner_parameters(&ivl, reverse).unwrap(),
                Vec::<f64>::new()
            );
            let FilletLawKind::BSpline { law_curve, .. } = &along.kind else {
                panic!("a B-spline law")
            };
            // no piece halved: each of the map's pieces is one quintic of the law
            let (knots, _) = law_curve.knots(None).unwrap();
            assert!(knots.len() <= 4 * 32 + 1, "{}", knots.len());
            for i in -10..=50 {
                let t = t0 + (t1 - t0) * f64::from(i) / 40.0;
                let share = (angle(t) + PI / 2.0) / PI;
                // (past the ends: on round the circle)
                let share = if i < 0 && share > 0.5 {
                    share - 2.0
                } else {
                    share
                };
                let share = if i > 40 && share < 0.5 {
                    share + 2.0
                } else {
                    share
                };
                let share = if reverse { 1.0 - share } else { share };
                let [r, dr, _] = along.evaluate(t, &ivl, reverse).unwrap();
                assert!(
                    (r - (1.0 + share)).abs() < 1e-11,
                    "{reverse} {t}: {r} {share}"
                );
                if i == -10 || i == 50 {
                    continue;
                }
                let h = 1e-6;
                let fd = ((angle(t + h) - angle(t - h)) / (2.0 * h)) / PI;
                let fd = if reverse { -fd } else { fd };
                assert!(
                    (dr - fd).abs() < 1e-6 * (1.0 + fd.abs()),
                    "{reverse} {t}: {dr} {fd}"
                );
            }
        }
    }

    /// A straight edge as a rational line whose weights are 0.001 and 1: its point is
    /// `x(t) = t / (0.001 (1 - t) + t)` along it, so the share of its length `x(t)` has come
    /// is that, rising from 0 to 1. The map, where it is made, follows it to `1e-9` and never
    /// runs backward; a linear law along the edge then reads 1 + x(t), never below 1.
    #[test]
    fn a_rational_line_of_uneven_weights_maps_forward_or_not_at_all() {
        let k = Kernel::default();
        let line = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &[Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)],
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[0.001, 1.0]),
            trim: None,
        })
        .unwrap();
        let curve = Curve::from(line);
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let x = |t: f64| t / (0.001 * (1.0 - t) + t);
        if let Some(map) = ArcLengthMap::for_edge(&k, &curve, &ivl, 0.5).unwrap() {
            let mut last = f64::NEG_INFINITY;
            for i in 0..=400 {
                let t = f64::from(i) / 400.0;
                let u = map.map(t);
                assert!(u >= last, "{t}: {u} after {last}");
                assert!((u - x(t)).abs() < 1e-9, "{t}: {u} vs {}", x(t));
                last = u;
            }
        }
        let law = FilletLaw::linear(1.0, 2.0, None);
        if let Some(mut along) = law.along_arc_length(&k, &curve, &ivl, false, 0.5).unwrap() {
            for i in 0..=400 {
                let t = f64::from(i) / 400.0;
                let [r, _, _] = along.evaluate(t, &ivl, false).unwrap();
                assert!((r - (1.0 + x(t))).abs() < 1e-9, "{t}: {r}");
            }
        }
    }

    #[test]
    fn inverse_undoes_the_map() {
        let nodes: Vec<Node> = (0..=8).map(|i| node(-0.5 + 0.25 * f64::from(i))).collect();
        let map = ArcLengthMap {
            interval: Extent1d::from_min_max(0.0, 1.0),
            first: nodes[0],
            last: nodes[8],
            s0: node(0.0).s,
            scale: 1.0 / (node(1.0).s - node(0.0).s),
            nodes,
        };
        assert!(map.map(0.0).abs() < 1e-15 && (map.map(1.0) - 1.0).abs() < 1e-15);
        for t in [-0.7, -0.5, -0.1, 0.0, 0.2, 0.5, 0.77, 1.0, 1.5, 1.9] {
            let back = map.inverse(map.map(t));
            assert!((back - t).abs() < 1e-12, "{t}: {back}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
