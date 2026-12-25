
    use super::*;
    use crate::nurbs::math::{CPoint, NOW};

    /// The cubic (0,0) (1,1) (2,-1) (3,0) leaves at 45 degrees, turns to -atan(1/2) at its
    /// middle, where its curvature is zero, and back to 45: its turn is 2 (atan 1 + atan 1/2).
    /// The kink there in the curvature's size used to stop the sweep.
    #[test]
    fn a_spline_that_bends_the_other_way_has_its_whole_turn() {
        let net = [(0.0, 0.0), (1.0, 1.0), (2.0, -1.0), (3.0, 0.0)]
            .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, 0.0)));
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let piece = Piece::Spline(NurbCurve::new(net.to_vec(), 3, knots).unwrap());
        let want = 2.0 * (det::atan(1.0) + det::atan(0.5));
        let turn = piece.tangent_turn().unwrap();
        assert!((turn - want).abs() < 2e-6, "{turn} vs {want}");
    }

    /// A flat cubic in a tilted plane, bending both ways, whose last tangent is square to its first:
    /// turning its frame in the plane gives the frame the integration gives, and carries the first
    /// tangent to the last. One that leaves its plane has no such turn.
    #[test]
    fn a_flat_spline_s_frame_is_turned_in_its_plane() {
        let (x, y) = (Vec3::new(0.6, 0.0, 0.8), Vec3::new(0.0, 1.0, 0.0));
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let flat = [(0.0, 0.0), (1.0, 1.0), (2.0, -1.0), (3.0, -2.0)];
        let curve = |lift: f64| {
            let mut net = flat.map(|(a, b)| x * a + y * b);
            net[3] += x.cross(y) * lift;
            NurbCurve::new(net.map(CPoint::from_point).to_vec(), 3, knots.clone()).unwrap()
        };
        let c = curve(0.0);
        let turned = flat_transport(&c, 1.0, 1e-12).unwrap().unwrap();
        let (_, last, integrated) = spline_at(&c, 1.0).unwrap();
        for (a, b) in turned.iter().zip(integrated) {
            assert!((*a - b).length() < 1e-10, "{turned:?} != {integrated:?}");
        }
        let first = spline_derivatives(&c, 0.0).unwrap().0.unitize().unwrap();
        assert!(first.dot(last).abs() < 1e-14);
        assert!((apply(&turned, first) - last).length() < 1e-14);
        assert!(flat_transport(&curve(0.1), 1.0, 1e-12).unwrap().is_none());
    }

    /// Two cubics in space whose frames the integration cannot take to [`SPLINE_ACCURACY`]: each
    /// arrives as a rotation that carries the first tangent to the last.
    #[test]
    fn a_spline_s_frame_passes_a_sharp_bend_in_space() {
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        for net in [
            [
                [4.86, 2.14, 1.84],
                [0.69, 8.41, 2.91],
                [1.64, 0.56, 7.99],
                [3.24, 8.52, 0.11],
            ],
            [
                [2.07, 5.49, 3.88],
                [1.46, 9.7, 3.0],
                [5.48, 1.33, 6.04],
                [3.65, 1.96, 4.33],
            ],
        ] {
            let points = net.map(|[x, y, z]| CPoint::from_point(Vec3::new(x, y, z)));
            let c = NurbCurve::new(points.to_vec(), 3, knots.clone()).unwrap();
            let (_, last, m) = spline_at(&c, 1.0).unwrap();
            let first = spline_derivatives(&c, 0.0).unwrap().0.unitize().unwrap();
            assert!((apply(&m, first) - last).length() < 1e-8, "{net:?}: {m:?}");
            let [x, y, z] = m;
            assert!((x.cross(y) - z).length() < 1e-8, "{net:?}: {m:?}");
            for (a, b) in [(x, y), (y, z), (z, x)] {
                assert!(
                    a.dot(b).abs() < 1e-8 && (a.length() - 1.0).abs() < 1e-8,
                    "{net:?}: {m:?}"
                );
            }
        }
    }

    #[test]
    fn a_tiny_last_spline_span_does_not_repeat_the_frame_rotation() {
        // The first quadratic turns from +x to (1,1,0). The last span is
        // straight along that tangent, so its exact transport is the identity,
        // even though its parameter width is below the integrator's raw-domain guard.
        let knot = 1.0 - 1e-13;
        let points = vec![
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(2.0, 1.0, 0.0, NOW),
        ];
        let before =
            NurbCurve::new(points.clone(), 2, vec![0.0, 0.0, 0.0, knot, knot, knot]).unwrap();
        let mut points = points;
        points.push(CPoint::new(3.0, 2.0, 0.0, NOW));
        points.push(CPoint::new(4.0, 3.0, 0.0, NOW));
        let full =
            NurbCurve::new(points, 2, vec![0.0, 0.0, 0.0, knot, knot, 1.0, 1.0, 1.0]).unwrap();
        let (_, _, expected) = spline_at(&before, 1.0).unwrap();
        let (_, _, actual) = spline_at(&full, 1.0).unwrap();
        for (a, b) in actual.iter().zip(expected) {
            assert!((*a - b).length() < 1e-10, "{actual:?} != {expected:?}");
        }
    }

    #[test]
    fn a_tiny_last_spline_span_keeps_its_length_and_stations() {
        let knot = 1.0 - 1e-13;
        let curve = NurbCurve::new(
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(2.0, 1.0, 0.0, NOW),
                CPoint::new(3.0, 2.0, 0.0, NOW),
                CPoint::new(4.0, 3.0, 0.0, NOW),
            ],
            2,
            vec![0.0, 0.0, 0.0, knot, knot, 1.0, 1.0, 1.0],
        )
        .unwrap();
        // First span: B(t) = (2t, t², 0), 0 <= t <= 1, so its length
        // is integral 2 sqrt(1+t²) dt = sqrt(2) + ln(1+sqrt(2)).
        // The final straight span adds |(4,3,0)-(2,1,0)| = 2 sqrt(2).
        let root2 = det::sqrt(2.0);
        let expected = 3.0 * root2 + det::ln(1.0 + root2);
        let length = Piece::Spline(curve.clone()).length().unwrap();
        assert!((length - expected).abs() < 1e-9 * expected);
        for f in [0.99, 0.999, 0.9999] {
            let (at, _, _) = spline_at(&curve, f).unwrap();
            assert!(at.x > 3.9 && at.y > 2.9, "f={f}: {at:?}");
            assert!((at.x - at.y - 1.0).abs() < 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
