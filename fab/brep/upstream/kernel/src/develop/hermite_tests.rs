
    use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

    use super::{cubic, fourth, nodes, remainder, smooth_pieces, ROUNDING};
    use crate::develop::plane::Planar;
    use crate::eval::{Curve, Frame, Surface};
    use crate::math::{Vec2, Vec3};
    use crate::prism::profile::Seg2;

    /// The quarter of the unit circle as its rational quadratic, (1, 0) and (0, 1) of weight 1
    /// and (1, 1) of weight √½ between.
    fn quarter() -> Curve {
        let s = FRAC_1_SQRT_2;
        Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![[1.0, 0.0, 0.0, 1.0], [s, s, 0.0, s], [0.0, 1.0, 0.0, 1.0]],
        }
    }

    /// A quarter of the unit circle as its rational quadratic, (1, 0) and (0, 1) of weight 1 and
    /// (1, 1) of weight √½ between, is followed by 32 cubic pieces, each proved within 7.21e-7 of
    /// it. About c = (1, 0), its weighted points are A = (0, 0), (0, 0.70711), (−1, 1) and its
    /// weights w = 1, 0.70711, 1. A′ is at most 2 · |(−1, 0.29289)| = 2.08402 long, A″ at most
    /// 2 · |(−1, −0.41421)| = 2.16478, and A‴ is 0; |w′| ≤ 2 · 0.29289 = 0.58579, |w″| ≤ 2 ·
    /// 0.58579 = 1.17157. The curve less c is at most √2 = 1.41421 long and w at least 0.70711, so
    /// |c′| ≤ (2.08402 + 0.58579 · 1.41421) / 0.70711 = 4.11882, |c″| ≤ (2.16478 + 2 · 0.58579 ·
    /// 4.11882 + 1.17157 · 1.41421) / 0.70711 = 12.2289, |c‴| ≤ (3 · 0.58579 · 12.2289 + 3 ·
    /// 1.17157 · 4.11882) / 0.70711 = 50.865 and |c⁗| ≤ (4 · 0.58579 · 50.865 + 6 · 1.17157 ·
    /// 12.2289) / 0.70711 = 290.12. Carried rigidly (the map's bounds 1, 0, 0, 0), a piece over a
    /// step h lies within h⁴/384 · 290.12 of the curve: 1.153e-5 at h = 1/16, over 1e-5, and
    /// 7.21e-7 at 1/32. Each piece is checked at seven points against the curve at the same
    /// parameter, and against the circle (its true |c⁗| is about 22.6, so it lies within about
    /// 5.6e-8 of both).
    #[test]
    fn a_quarter_circle_is_followed_by_cubic_pieces_within_their_bound() {
        let s = FRAC_1_SQRT_2;
        let curve = quarter();
        let pieces = smooth_pieces(&curve, [0.0, 1.0])
            .unwrap_or_else(|| panic!("a rational quadratic is smooth"));
        let [piece] = pieces.as_slice() else {
            panic!("one Bézier piece: {pieces:?}")
        };
        let rates = piece.rates();
        for (got, want) in rates.iter().zip([4.11882, 12.2289, 50.865, 290.12]) {
            assert!((got - want).abs() < 1e-4 * want, "{rates:?}");
        }
        let f4 = fourth(rates, [1.0, 0.0, 0.0, 0.0]);
        let bound = remainder(1.0 / 32.0, f4);
        assert!(
            (bound - 7.21e-7).abs() < 1e-9 && remainder(1.0 / 16.0, f4) > 1e-5,
            "{bound}"
        );
        let ts = nodes(|t0, t1| Some(remainder(t1 - t0, f4)), [0.0, 1.0], 1e-5)
            .unwrap_or_else(|| panic!("followed"));
        assert_eq!(ts.len(), 33, "{ts:?}");
        let exact = |t: f64| {
            let (u, v) = ((1.0 - t) * (1.0 - t), t * t);
            let m = 2.0 * t * (1.0 - t) * s;
            Vec2::new(u + m, m + v) * (1.0 / (u + m + v))
        };
        for w in ts.windows(2) {
            let [t0, t1] = [w[0], w[1]];
            let (Some((p0, d0)), Some((p3, d3))) = (piece.at(t0), piece.at(t1)) else {
                panic!("{t0} {t1}")
            };
            let flat = |p: Vec3| Vec2::new(p.x, p.y);
            let seg = cubic(flat(p0), flat(d0), flat(p3), flat(d3), t1 - t0);
            assert!(matches!(seg, Seg2::Cubic { .. }));
            for i in 1..8 {
                let u = f64::from(i) / 8.0;
                let q = seg.point_at(u);
                let off = q.dist(exact(t0 + u * (t1 - t0)));
                assert!(
                    off <= bound && (q.len() - 1.0).abs() <= bound,
                    "at {t0} + {u}: {off}, {}",
                    q.len()
                );
            }
        }
    }

    /// A traced intersection holds no derivatives: it has no smooth pieces to follow.
    #[test]
    fn a_traced_intersection_has_no_smooth_pieces() {
        let leader = Curve::Line {
            start: [0.0, 0.0, 0.0],
            end: [1.0, 0.0, 0.0],
        };
        let plane = |n: [f64; 3]| Surface::Plane {
            origin: [0.0; 3],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: n,
        };
        let traced = Curve::SurfaceIntersection {
            surfaces: [
                Box::new(plane([0.0, 1.0, 0.0])),
                Box::new(plane([0.0, 0.0, 1.0])),
            ],
            leader: Box::new(leader),
            tolerance: 1e-6,
        };
        assert!(smooth_pieces(&traced, [0.0, 1.0]).is_none());
    }

    /// A piece's slack is the rounding of reading it. The line from (1, 2, 2) to (4, 6, 2),
    /// 3 from the origin at t = 0 and 5 long, over t from 0 to 1: ROUNDING · (3 + 5 · 1) =
    /// 8 ROUNDING. The circle of radius 2 about (0, 3, 4), 5 from the origin, its axes unit and
    /// square: every derivative at most 2 long, and ROUNDING · (5 + 2) = 7 ROUNDING. The quarter
    /// circle's one Bézier piece, of degree 2: its longest weighted point is 1 long, its heaviest
    /// weight 1, its furthest point (1, 1) √2 from the origin and its least weight √½, so
    /// 5 · 2 · ROUNDING · (1 + √2 · 1) / √½ = 10 ROUNDING (2 + √2) = 34.142 ROUNDING
    /// (4.8519e-13).
    #[test]
    fn a_pieces_slack_is_the_rounding_of_reading_it() {
        let near = |got: f64, want: f64| (got - want).abs() <= 1e-9 * want;
        let line = Curve::Line {
            start: [1.0, 2.0, 2.0],
            end: [4.0, 6.0, 2.0],
        };
        let pieces = smooth_pieces(&line, [0.0, 1.0]).unwrap_or_else(|| panic!("a line"));
        let [piece] = pieces.as_slice() else {
            panic!("one piece: {pieces:?}")
        };
        assert!(near(piece.slack(), 8.0 * ROUNDING), "{}", piece.slack());
        let circle = Curve::Circle {
            frame: Frame {
                origin: [0.0, 3.0, 4.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 2.0,
        };
        let pieces = smooth_pieces(&circle, [0.0, 1.0]).unwrap_or_else(|| panic!("a circle"));
        let [piece] = pieces.as_slice() else {
            panic!("one piece: {pieces:?}")
        };
        assert!(near(piece.rates()[0], 2.0), "{:?}", piece.rates());
        assert!(near(piece.slack(), 7.0 * ROUNDING), "{}", piece.slack());
        let pieces = smooth_pieces(&quarter(), [0.0, 1.0]).unwrap_or_else(|| panic!("smooth"));
        let [piece] = pieces.as_slice() else {
            panic!("one piece: {pieces:?}")
        };
        let want = 10.0 * ROUNDING * (2.0 + SQRT_2);
        assert!(
            (piece.slack() - want).abs() <= 1e-3 * want,
            "{} {want}",
            piece.slack()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
