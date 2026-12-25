
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers
    use super::*;

    const W: f64 = std::f64::consts::FRAC_1_SQRT_2;

    /// A quarter of the cylinder of radius 5 about z, from x to y, z from 0 to 10: u along the
    /// circle (rational quadratic), v along the axis.
    fn quarter_cylinder() -> Record {
        let row =
            |x: f64, y: f64, w: f64| vec![[x * w, y * w, 0.0, w], [x * w, y * w, 10.0 * w, w]];
        Record::RationalSpline {
            u_knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: vec![row(5.0, 0.0, 1.0), row(5.0, 5.0, W), row(0.0, 5.0, 1.0)],
        }
    }

    /// The cylinder's section by the plane z = x scaled by `r / 5` across the axis: on the
    /// cylinder for `r = 5`, an ellipse from (5, 0, 5) to (0, 5, 0) there.
    fn section(r: f64) -> RecordCurve {
        let s = r / 5.0;
        RecordCurve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [5.0 * s, 0.0, 5.0, 1.0],
                [5.0 * s * W, 5.0 * s * W, 5.0 * W, W],
                [0.0, 5.0 * s, 0.0, 1.0],
            ],
        }
    }

    /// A full turn about z in four quarter arcs (rational quadratic, its parameter over [0, 1]):
    /// per point its x and y on the unit circle and its weight.
    fn full_turn() -> Vec<(f64, f64, f64)> {
        vec![
            (1.0, 0.0, 1.0),
            (1.0, 1.0, W),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, W),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, W),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, W),
            (1.0, 0.0, 1.0),
        ]
    }

    const FULL_TURN_KNOTS: [f64; 12] = [
        0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
    ];

    #[test]
    fn a_curve_on_the_surface_gets_a_proved_polyline_pcurve() {
        let k = Kernel::default();
        let tol = 1e-4;
        let (knots, points) = proved_pcurve(
            &k,
            &quarter_cylinder(),
            [[0.0, 1.0], [0.0, 1.0]],
            &section(5.0),
            [0.0, 1.0],
            tol,
        )
        .unwrap()
        .expect("a proved pcurve");
        // degree 1, clamped, one knot per node and one more at each end
        assert_eq!(knots.len(), points.len() + 2);
        assert_eq!((knots[0], knots[knots.len() - 1]), (0.0, 1.0));
        // v runs from 0.5 to 0 along a cosine: not straight, so the correspondence was halved
        assert!(points.len() > 2, "{points:?}");
        let (first, last) = (points[0], points[points.len() - 1]);
        assert!(
            (first[0]).abs() < 1e-9 && (first[1] - 0.5).abs() < 1e-9,
            "{first:?}"
        );
        assert!(
            (last[0] - 1.0).abs() < 1e-9 && last[1].abs() < 1e-9,
            "{last:?}"
        );
        // the knots increase with the nodes
        assert!(knots.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn a_ruling_line_gets_a_proved_pcurve_along_it() {
        // the cylinder's line at u = 0 (x = 5, y = 0), its parameter the record's z / 10
        let k = Kernel::default();
        let line = RecordCurve::Line {
            start: [5.0, 0.0, 0.0],
            end: [5.0, 0.0, 10.0],
        };
        let (knots, points) = proved_pcurve(
            &k,
            &quarter_cylinder(),
            [[0.0, 1.0], [0.0, 1.0]],
            &line,
            [0.25, 0.75],
            1e-6,
        )
        .unwrap()
        .expect("a pcurve");
        assert_eq!(knots.first(), Some(&0.25));
        assert_eq!(knots.last(), Some(&0.75));
        assert_eq!(knots.len(), points.len() + 2);
        for p in &points {
            assert!(p[0].abs() < 1e-9, "{p:?}");
        }
    }

    #[test]
    fn a_curve_off_the_surface_gets_none() {
        let k = Kernel::default();
        let made = proved_pcurve(
            &k,
            &quarter_cylinder(),
            [[0.0, 1.0], [0.0, 1.0]],
            &section(5.1),
            [0.0, 1.0],
            1e-4,
        )
        .unwrap();
        assert!(made.is_none());
        // and a line off the surface gets none either
        let line = RecordCurve::Line {
            start: [6.0, 0.0, 0.0],
            end: [6.0, 0.0, 10.0],
        };
        let k = Kernel::default();
        let none = proved_pcurve(
            &k,
            &quarter_cylinder(),
            [[0.0, 1.0], [0.0, 1.0]],
            &line,
            [0.0, 1.0],
            1e-4,
        )
        .unwrap();
        assert!(none.is_none());
    }

    /// Two rail knots close together (#32511, from review): the cylinder's line at u = 0 as a
    /// quadratic spline whose speed changes at knots 0.5 and 0.5 + `gap`, a gap a rounding
    /// wide (inside `CLOSE_CUTS`) and one a little wider. The crossings near each other are cut
    /// as a group, so either the pcurve is refused or every point of it, in the sliver between
    /// the knots as elsewhere, is within the tolerance of the rail at the same parameter. The
    /// rounding-wide gap is refused (its nodes would be closer than `CLOSE_CUTS`); the wider one
    /// must be proved.
    #[test]
    fn a_rail_with_two_knots_close_together_gets_a_pcurve_bounded_on_every_span() {
        use crate::geom::vector2d::Point2;
        let tol = 1e-6;
        let domain = [[0.0, 1.0], [0.0, 1.0]];
        for gap in [2e-11, 3e-10] {
            let k = Kernel::default();
            let (a, b) = (0.5, 0.5 + gap);
            let rail = RecordCurve::Spline {
                knots: vec![0.0, 0.0, 0.0, a, b, 1.0, 1.0, 1.0],
                points: [0.0, 3.0, 5.0, 6.0, 10.0]
                    .iter()
                    .map(|&z| [5.0, 0.0, z])
                    .collect(),
            };
            let Some((knots, points)) =
                proved_pcurve(&k, &quarter_cylinder(), domain, &rail, [0.0, 1.0], tol).unwrap()
            else {
                // nodes closer than `CLOSE_CUTS` in t are refused; a wider gap is proved
                assert!(gap < 1e-10, "refused with knots {gap} apart");
                continue;
            };
            assert_eq!(knots.len(), points.len() + 2, "{gap}");
            assert!(knots.windows(2).all(|w| w[0] <= w[1]), "{gap} {knots:?}");
            let (surf, _) =
                crate::surface::from_parameters::from_parameters(&k, &quarter_cylinder(), domain)
                    .unwrap();
            let edge =
                crate::curve::from_parameters::from_parameters(&k, &rail, [0.0, 1.0]).unwrap();
            // node i sits at knots[i + 1]; the pcurve is the straight line between nodes
            let ts = &knots[1..knots.len() - 1];
            let pcurve_at = |t: f64| -> [f64; 2] {
                let i = ts
                    .iter()
                    .rposition(|&s| s <= t)
                    .unwrap_or(0)
                    .min(ts.len() - 2);
                let (s0, s1) = (ts[i], ts[i + 1]);
                let f = if s1 > s0 {
                    ((t - s0) / (s1 - s0)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (p, q) = (points[i], points[i + 1]);
                [p[0] + f * (q[0] - p[0]), p[1] + f * (q[1] - p[1])]
            };
            let mut at: Vec<f64> = (0..=400).map(|i| f64::from(i) / 400.0).collect();
            at.extend((0..=8).map(|i| a + gap * f64::from(i) / 8.0));
            at.extend(ts.iter().copied());
            for t in at {
                let [u, v] = pcurve_at(t);
                let on = surf.evaluate_point(&k, Point2::new(u, v)).unwrap();
                let want = edge.curve.evaluate_point(&k, t).unwrap();
                let off = on.distance(want);
                assert!(off <= tol, "{gap}: {off} at t = {t}");
            }
        }
    }

    /// A full-turn cone about z (radius 5 at z = 0 to 3 at z = 10, u round the axis in four
    /// quarter arcs, v along it) closes across u = 0 and 1, and its rim at z = 0 is one closed
    /// circle edge, its parameter the cone's u: both its ends lie at (5, 0, 0), one point on the
    /// seam. Found there, they are one (u, v), and no pcurve runs once round from a point to
    /// itself; tried at both sides of the seam, the rim gets its pcurve from u = 0 to u = 1 (or
    /// back), on v = 0 all along.
    #[test]
    fn a_closed_rim_round_a_full_turn_cone_gets_a_pcurve_across_its_seam() {
        let k = Kernel::default();
        let cone = Record::RationalSpline {
            u_knots: FULL_TURN_KNOTS.to_vec(),
            v_knots: vec![0.0, 0.0, 1.0, 1.0],
            homogeneous: full_turn()
                .into_iter()
                .map(|(x, y, w)| {
                    vec![
                        [5.0 * x * w, 5.0 * y * w, 0.0, w],
                        [3.0 * x * w, 3.0 * y * w, 10.0 * w, w],
                    ]
                })
                .collect(),
        };
        let rim = RecordCurve::RationalSpline {
            knots: FULL_TURN_KNOTS.to_vec(),
            homogeneous: full_turn()
                .into_iter()
                .map(|(x, y, w)| [5.0 * x * w, 5.0 * y * w, 0.0, w])
                .collect(),
        };
        let (knots, points) =
            proved_pcurve(&k, &cone, [[0.0, 1.0], [0.0, 1.0]], &rim, [0.0, 1.0], 1e-6)
                .unwrap()
                .expect("a pcurve across the seam");
        assert_eq!((knots[0], knots[knots.len() - 1]), (0.0, 1.0));
        assert_eq!(knots.len(), points.len() + 2);
        let (first, last) = (points[0], points[points.len() - 1]);
        assert_eq!((first[0] - last[0]).abs(), 1.0, "{first:?} {last:?}");
        for p in &points {
            assert!(p[1].abs() < 1e-9, "{p:?}");
        }
        // once round, monotone in u
        let up = points.windows(2).all(|w| w[0][0] <= w[1][0]);
        let down = points.windows(2).all(|w| w[0][0] >= w[1][0]);
        assert!(up || down, "{points:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
