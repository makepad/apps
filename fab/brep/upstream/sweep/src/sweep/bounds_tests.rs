
    use super::*;

    fn t(rows: &[&[f64]]) -> Tensor {
        Tensor::new(
            rows.iter()
                .map(|r| r.iter().map(|x| ivl(*x)).collect())
                .collect(),
        )
        .unwrap()
    }

    fn holds(x: Ivl, y: f64) -> bool {
        x.lo <= y && y <= x.hi && x.hi - x.lo <= 1e-12 * (1.0 + y.abs())
    }

    /// `f = u + 2 v` and `g = 1 - u v`: their product, its derivatives and its part over a box
    /// against the closed forms.
    #[test]
    fn a_product_its_derivatives_and_its_parts() {
        let f = t(&[&[0.0, 2.0], &[1.0, 3.0]]);
        let g = t(&[&[1.0, 1.0], &[1.0, 0.0]]);
        let h = f.product(&g);
        let point = |t: &Tensor, u: f64, v: f64| t.over([[u, u], [v, v]]).range();
        for (u, v) in [(0.0, 0.0), (0.3, 0.8), (1.0, 1.0), (1.25, -0.5)] {
            let (fv, gv) = (u + 2.0 * v, 1.0 - u * v);
            assert!(holds(point(&h, u, v), fv * gv), "{u} {v}");
            assert!(holds(point(&h.du(), u, v), gv - fv * v), "{u} {v}");
            assert!(holds(point(&h.dv(), u, v), 2.0 * gv - fv * u), "{u} {v}");
        }
        // 1 - u v over [0.5, 1] x [0.5, 1] runs from 0 to 0.75, met at corners
        let r = g.over([[0.5, 1.0], [0.5, 1.0]]).range();
        assert!(
            (r.lo - 0.0).abs() < 1e-12 && (r.hi - 0.75).abs() < 1e-12,
            "{r:?}"
        );
    }

    /// The quick form holds what the interval form's point values are, over boxes inside and a
    /// hair outside, near either end and narrow, and is no wider than a few roundings.
    #[test]
    fn the_quick_form_holds_the_exact_one() {
        let rows: Vec<Vec<Ivl>> = (0..6)
            .map(|i| {
                (0..8)
                    .map(|j| ivl(f64::from((i * 37 + j * 91) % 53) / 7.0 - 3.0))
                    .collect()
            })
            .collect();
        let t = Tensor::new(rows).unwrap();
        let q = Quick::of(&t);
        for b in [
            [[0.0, 1.0], [0.0, 1.0]],
            [[0.2, 0.3], [0.6, 0.9]],
            [[0.9999, 1.0], [0.0, 1e-9]],
            [[-1e-9, 0.1], [0.99, 1.0 + 1e-9]],
            [[0.7, 0.7], [0.4, 0.4]],
        ] {
            let (part, whole) = (q.over(b).unwrap(), t.over(b));
            let (a, e) = (part.range(), whole.range());
            assert!(
                (a.lo - e.lo).abs() < 1e-12 && (a.hi - e.hi).abs() < 1e-12,
                "{b:?}"
            );
            for v in [false, true] {
                let d = if v { whole.dv() } else { whole.du() }.range();
                let s = part.slope(v);
                assert!((s.lo - d.lo).abs() < 1e-11 && (s.hi - d.hi).abs() < 1e-11);
            }
            for (x, y) in [(0.0, 0.0), (0.5, 0.25), (1.0, 1.0)] {
                let [[u0, u1], [v0, v1]] = b;
                let (u, v) = (u0 + (u1 - u0) * x, v0 + (v1 - v0) * y);
                let at = t.over([[u, u], [v, v]]).range().mid();
                assert!(a.lo <= at && at <= a.hi);
            }
        }
        assert!(q.over([[0.0, 1.1], [0.0, 1.0]]).is_none());
    }

    /// `u² (1 + v)` vanishes on u = 0 and `(1 - v) u` on v = 1: divided by the distance from there.
    #[test]
    fn a_side_it_vanishes_on_is_divided_out() {
        let f = t(&[&[0.0, 0.0], &[0.0, 0.0], &[1.0, 2.0]]);
        let g = f.without_side(0).unwrap();
        assert!(holds(g.over([[0.4, 0.4], [0.5, 0.5]]).range(), 0.4 * 1.5));
        let f = t(&[&[0.0, 0.0], &[1.0, 0.0]]);
        assert!(f.side_size(3) == 0.0 && f.side_size(2) == 1.0);
        let g = f.without_side(3).unwrap();
        assert!(holds(g.over([[0.7, 0.7], [0.2, 0.2]]).range(), 0.7));
    }

    /// `x² - 0.01` over `[-0.1, 0.1]`: nought at both ends, -0.01 in the middle, which is the
    /// chord bound exactly (f'' = 2).
    #[test]
    fn a_chord_less_the_bend_bounds_a_parabola() {
        let low = above_chord(ivl(0.0), ivl(0.0), 0.2, ivl(2.0));
        assert!(low <= -0.01 && low > -0.01 - 1e-12, "{low}");
    }

    /// A quarter circle as a rational quadratic: its point, tangent and second derivative over a
    /// part hold those of its points.
    #[test]
    fn a_rational_arc_is_held() {
        let w = 0.5f64.sqrt();
        let arc = Curve2::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![[1.0, 0.0, 1.0], [w, w, w], [0.0, 1.0, 1.0]],
        };
        let [net] = <[Net2; 1]>::try_from(Net2::of(&arc).unwrap()).unwrap();
        let whole = net.over([0.25, 0.5]);
        let at = |s: f64| {
            let (a, b, c) = ((1.0 - s) * (1.0 - s), 2.0 * s * (1.0 - s), s * s);
            let k = a + b * w + c;
            [(a + b * w) / k, (b * w + c) / k]
        };
        for i in 0..=8 {
            let s = 0.25 + 0.25 * f64::from(i) / 8.0;
            let p = at(s);
            let e = 1e-4;
            let (m, n) = (at(s - e), at(s + e));
            for d in 0..2 {
                assert!(whole.point[d].lo <= p[d] && p[d] <= whole.point[d].hi);
                let first = (n[d] - m[d]) / (2.0 * e);
                let second = (n[d] - 2.0 * p[d] + m[d]) / (e * e);
                assert!(whole.first[d].lo <= first + 1e-6 && first <= whole.first[d].hi + 1e-6);
                assert!(whole.second[d].lo <= second + 1e-4 && second <= whole.second[d].hi + 1e-4);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
