
    use super::*;
    fn number(x: f64) -> [f64; 4] {
        [x, 2.0 * x, -x, 1.0]
    }

    /// The embedding's coefficients give the same curve: a cubic with uneven knots, refined by
    /// breaks between and on its own, read at points across it; a space that does not hold the
    /// other's knots is refused.
    #[test]
    fn embedding_gives_the_same_curve_in_the_finer_space() {
        let from = Space::new(3, vec![0.0, 0.0, 0.0, 0.0, 0.3, 0.55, 1.0, 1.0, 1.0, 1.0]).unwrap();
        let to = from.refined(&[0.1, 0.3, 0.42, 0.8, 0.97]).unwrap();
        let points: Vec<[f64; 4]> = (0..from.count())
            .map(|i| {
                let x = i as f64;
                [x, x * x * 0.3 - 1.0, 0.2 * x * x * x - x, 1.0 + 0.1 * x]
            })
            .collect();
        let tie = embedding(&from, &to).unwrap();
        assert_eq!(tie.len(), to.count());
        let carried: Vec<[f64; 4]> = tie
            .iter()
            .map(|row| {
                row.iter()
                    .fold([0.0; 4], |s, &(m, c)| s.plus(points[m].times(c)))
            })
            .collect();
        for i in 0..=50 {
            let t = f64::from(i) / 50.0;
            let (a, b) = (
                from.eval(&points, t, 0).unwrap(),
                to.eval(&carried, t, 0).unwrap(),
            );
            for (x, y) in a.iter().zip(b) {
                assert!((x - y).abs() <= 1e-12, "t {t}: {a:?} {b:?}");
            }
        }
        let other = Space::new(3, vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]).unwrap();
        assert!(embedding(&from, &other).is_err());
    }

    #[test]
    fn confluent_cubic_fit_matches_independently_derived_hermite_controls() {
        // f(t)=2+3t-4t²+5t³; f(0)=2,f'(0)=3,f(1)=6,f'(1)=10.
        let conditions = vec![
            Cond { t: 1., der: 1 },
            Cond { t: 0., der: 0 },
            Cond { t: 1., der: 0 },
            Cond { t: 0., der: 1 },
        ];
        let operator = Interpolant::new(Space::polynomial(3, 0., 1.).unwrap(), conditions).unwrap();
        let controls = operator
            .fit(&[number(10.), number(2.), number(6.), number(3.)])
            .unwrap();
        for (actual, want) in controls.iter().zip([2., 3., 8. / 3., 6.]) {
            assert!((actual[0] - want).abs() < 1e-12);
        }
        for t in [0., 0.125, 0.5, 0.875, 1.] {
            let p = operator.space().eval(&controls, t, 0).unwrap();
            let expected = 2. + 3. * t - 4. * t * t + 5. * t * t * t;
            assert!((p[0] - expected).abs() < 1e-12);
            assert!((p[1] - 2. * expected).abs() < 1e-12);
            assert!((p[2] + expected).abs() < 1e-12);
        }
    }

    /// A bicubic polynomial lies in every tensor-product cubic space, so the complete
    /// interpolants of its values and end derivatives give it back, with its derivatives.
    #[test]
    fn tensor_fit_of_complete_interpolants_reproduces_a_bicubic() {
        let f = |u: f64, v: f64| 1.0 + 2.0 * u - v * v + 3.0 * u * u * u * v + u * v * v * v;
        let fu = |u: f64, v: f64| 2.0 + 9.0 * u * u * v + v * v * v;
        let fv = |u: f64, v: f64| -2.0 * v + 3.0 * u * u * u + 3.0 * u * v * v;
        let fuv = |u: f64, v: f64| 9.0 * u * u + 3.0 * v * v;
        let (ub, vb) = ([0.0, 0.25, 0.6, 1.0], [0.0, 0.5, 1.0]);
        let iu = Interpolant::complete(Space::with_breaks(3, &ub).unwrap(), &ub).unwrap();
        let iv = Interpolant::complete(Space::with_breaks(3, &vb).unwrap(), &vb).unwrap();
        let (cu, cv) = (iu.conds().to_vec(), iv.conds().to_vec());
        let net = tensor_fit(&iu, &iv, |k, l| {
            let (c, d) = (cu[k], cv[l]);
            match (c.der, d.der) {
                (0, 0) => f(c.t, d.t),
                (1, 0) => fu(c.t, d.t),
                (0, _) => fv(c.t, d.t),
                _ => fuv(c.t, d.t),
            }
        })
        .unwrap();
        for (u, v) in [(0.1, 0.9), (0.5, 0.3), (0.95, 0.05)] {
            let n0 = iu.space().basis(u, 0).unwrap();
            let n1 = iu.space().basis(u, 1).unwrap();
            let m0 = iv.space().basis(v, 0).unwrap();
            let m1 = iv.space().basis(v, 1).unwrap();
            assert!((contract(&net, &n0, &m0) - f(u, v)).abs() < 1e-12);
            assert!((contract(&net, &n1, &m0) - fu(u, v)).abs() < 1e-12);
            assert!((contract(&net, &n0, &m1) - fv(u, v)).abs() < 1e-12);
            assert!((contract(&net, &n1, &m1) - fuv(u, v)).abs() < 1e-12);
        }
    }

    /// Periodic cubic interpolation at `n` uniform knots of `cos 2πt`. On uniform knots the
    /// periodic spline is `Σ c_k B(t n − k)` with `c_k = λ cos(2πk/n)` (a Fourier mode stays a
    /// mode): at a knot the cubic B-splines weigh `(1, 4, 1) / 6`, so the value there is
    /// `λ cos(2πk/n) (4 + 2 cos 2δ) / 6` with `δ = π/n`, and interpolation gives
    /// `λ = 6 / (4 + 2 cos 2δ)`. Halfway between knots they weigh `(1, 23, 23, 1) / 48`, so with
    /// `θ` the angle there, `c_k + c_{k+1} = 2λ cos θ cos δ` and `c_{k−1} + c_{k+2} =
    /// 2λ cos θ cos 3δ` give `S = λ cos θ (2 cos 3δ + 46 cos δ) / 48`. The seam closes with
    /// its value, slope and curvature, and the clamped form's end controls are the seam's value.
    #[test]
    fn periodic_cubic_interpolation_is_the_closed_form_fourier_mode() {
        use cad_geom::det::cos;
        use std::f64::consts::PI;
        let n = 8usize;
        let breaks: Vec<f64> = (0..=n).map(|k| k as f64 / n as f64).collect();
        let space = Space::with_breaks(3, &breaks).unwrap();
        let nodes: Vec<f64> = breaks[..n].to_vec();
        let operator = Interpolant::periodic(space, nodes.clone()).unwrap();
        let data: Vec<f64> = nodes.iter().map(|t| cos(2.0 * PI * t)).collect();
        let c = operator.fit(&data).unwrap();
        let sp = operator.space();
        let d = PI / n as f64;
        let lambda = 6.0 / (4.0 + 2.0 * cos(2.0 * d));
        for k in 0..n {
            let t = (k as f64 + 0.5) / n as f64;
            let want = lambda * cos(2.0 * PI * t) * (2.0 * cos(3.0 * d) + 46.0 * cos(d)) / 48.0;
            assert!((sp.eval(&c, t, 0).unwrap() - want).abs() < 1e-12, "{t}");
            assert!((sp.eval(&c, nodes[k], 0).unwrap() - data[k]).abs() < 1e-12);
        }
        for der in 0..3 {
            let (a, b) = (
                sp.eval(&c, 0.0, der).unwrap(),
                sp.eval(&c, 1.0, der).unwrap(),
            );
            assert!(
                (a - b).abs() < 1e-9 * (1.0 + a.abs()),
                "order {der}: {a} {b}"
            );
        }
        assert!((c[0] - c[c.len() - 1]).abs() < 1e-12);
        // a constant stays itself; data of the wrong length and nodes past the seam are refused
        let one = operator.fit(&vec![2.5; n]).unwrap();
        assert!(one.iter().all(|x| (x - 2.5).abs() < 1e-12));
        assert_eq!(operator.fit(&[1.0]).unwrap_err(), Refusal::CurveDefinition);
        let sp2 = Space::with_breaks(3, &breaks).unwrap();
        let mut past = nodes.clone();
        past[n - 1] = 1.0;
        assert_eq!(
            Interpolant::periodic(sp2.clone(), past).unwrap_err(),
            Refusal::Parameter
        );
        assert_eq!(
            Interpolant::periodic(sp2, nodes[1..].to_vec()).unwrap_err(),
            Refusal::CurveDefinition
        );
    }

    /// Periodic interpolation on a short domain is the unit domain's scaled: one cubic span over
    /// `[0, 1e-6]` with its value at 0 given closes on itself only as a constant (its value,
    /// slope and curvature equal at both ends leave `c₁ + c₂ + c₃ = 0`, `2c₂ + 3c₃ = 0` and
    /// `6c₃ = 0` of its power form), so every control value is the given 2.5. Its seam rows,
    /// unscaled, grow as `1e6^d` and the factorisation called the system singular.
    #[test]
    fn periodic_interpolation_on_a_short_domain_is_the_unit_domains() {
        for h in [1e-6, 1.0, 1e6] {
            let operator =
                Interpolant::periodic(Space::polynomial(3, 0.0, h).unwrap(), vec![0.0]).unwrap();
            let c = operator.fit(&[2.5]).unwrap();
            assert!(c.iter().all(|x| (x - 2.5).abs() < 1e-12), "{h}: {c:?}");
        }
    }

    /// The periodic system as it was factored before its seam rows were equilibrated: the seam
    /// row of order d scaled by `(b - a)^d` only. The rows take 0 as data, so where this
    /// factorises its solution is the equilibrated system's.
    fn periodic_lu_scaled_by_the_domain(space: &Space, nodes: &[f64]) -> Result<Lu> {
        let (n, p) = (space.count(), space.degree());
        let [a, b] = space.domain();
        let mut m = vec![0.0; n * n];
        let mut put = |r: usize, (first, values): (usize, Vec<f64>), sign: f64| {
            for (k, v) in values.iter().enumerate() {
                m[r * n + first + k] += sign * v;
            }
        };
        for (r, &t) in nodes.iter().enumerate() {
            put(r, space.basis(t, 0)?, 1.0);
        }
        let mut scale = 1.0;
        for der in 0..p {
            put(nodes.len() + der, space.basis(b, der)?, scale);
            put(nodes.len() + der, space.basis(a, der)?, -scale);
            scale *= b - a;
        }
        Lu::new(n, m)
    }

    /// The largest weight a derivative of order `der` at the seam puts on a control value (of
    /// the basis at `a` or `b`): rounding of the controls by `ε` moves that derivative by up to
    /// this weight times `ε` times the controls' size, so a seam jump is judged against it.
    fn seam_weight(space: &Space, der: usize) -> f64 {
        let [a, b] = space.domain();
        [a, b]
            .iter()
            .flat_map(|&t| space.basis(t, der).unwrap().1)
            .fold(0.0_f64, |m, x| m.max(x.abs()))
    }

    /// A span of 1e-8 beside the seam: with cubic breaks `[0, 1e-8, 0.5, 1]` the first B-splines'
    /// second derivatives at 0 are of order `6 / h₁² = 6e16` (`h₁` = 1e-8), so the curvature
    /// seam row scaled by the domain's length (1) alone set the pivot floor near 6000 and the
    /// system was refused as singular. Equilibrated, it is built. A constant is periodic, so
    /// constant data gives every control value that constant (the interpolant is unique), to
    /// the system's conditioning: the slope seam row's weights at `b` are `3 / 0.5 = 6` against
    /// `3 / h₁ = 3e8` at `a`, so the controls next to `b` are fixed only through a coupling of
    /// `2e-8` and carry rounding of `ε / 2e-8 ≈ 1.1e-8` of their size (bounded here by 1e-7,
    /// a margin of ten). `cos 2πt` at the nodes is met at the nodes, and the seam closes: each
    /// seam row's residual, divided by its largest weight, is at rounding level (the derivative
    /// of order d at `a` is itself only known to that weight times `ε` times the controls'
    /// size).
    #[test]
    fn periodic_interpolation_beside_a_very_short_span_is_built() {
        use cad_geom::det::cos;
        use std::f64::consts::PI;
        let breaks = [0.0, 1e-8, 0.5, 1.0];
        let nodes = breaks[..3].to_vec();
        let space = Space::with_breaks(3, &breaks).unwrap();
        assert_eq!(
            periodic_lu_scaled_by_the_domain(&space, &nodes).unwrap_err(),
            Refusal::Singular
        );
        let operator = Interpolant::periodic(space, nodes.clone()).unwrap();
        let one = operator.fit(&[2.5; 3]).unwrap();
        assert!(one.iter().all(|x| (x - 2.5).abs() < 1e-7 * 2.5), "{one:?}");
        let data: Vec<f64> = nodes.iter().map(|t| cos(2.0 * PI * t)).collect();
        let c = operator.fit(&data).unwrap();
        let sp = operator.space();
        let size = c.iter().fold(1.0_f64, |m, x| m.max(x.abs()));
        for (t, y) in nodes.iter().zip(&data) {
            assert!(
                (sp.eval(&c, *t, 0).unwrap() - y).abs() < 1e-12 * size,
                "{t}"
            );
        }
        for der in 0..3 {
            let jump = sp.eval(&c, 1.0, der).unwrap() - sp.eval(&c, 0.0, der).unwrap();
            let w = seam_weight(sp, der);
            assert!(
                jump.abs() <= 1e-12 * w * size,
                "order {der}: {jump} (weight {w})"
            );
        }
    }

    /// On ordinary spacing the equilibrated seam rows change nothing: the rows take 0 as data,
    /// so scaling one leaves the solution, and the controls agree with the system scaled by the
    /// domain's length alone to rounding (1e-12 of their size), uniform and uneven breaks, on
    /// the unit domain and a longer one, cubic and linear.
    #[test]
    fn equilibrated_seam_rows_leave_ordinary_periodic_fits_unchanged() {
        use cad_geom::det::{cos, sin};
        use std::f64::consts::PI;
        let uniform: Vec<f64> = (0..=8).map(|k| k as f64 / 8.0).collect();
        let cases: [(usize, Vec<f64>); 4] = [
            (3, uniform),
            (3, vec![0.0, 0.2, 0.45, 0.7, 1.0]),
            (3, vec![0.0, 0.4, 1.9, 2.2, 3.0]),
            (1, vec![0.0, 0.3, 1.1, 2.0]),
        ];
        for (degree, breaks) in cases {
            let l = breaks[breaks.len() - 1];
            let nodes = breaks[..breaks.len() - 1].to_vec();
            let space = Space::with_breaks(degree, &breaks).unwrap();
            let reference = periodic_lu_scaled_by_the_domain(&space, &nodes).unwrap();
            let operator = Interpolant::periodic(space, nodes.clone()).unwrap();
            let data: Vec<f64> = nodes
                .iter()
                .map(|t| cos(2.0 * PI * t / l) + 0.3 * sin(4.0 * PI * t / l))
                .collect();
            let c = operator.fit(&data).unwrap();
            let mut rhs = data.clone();
            rhs.resize(c.len(), 0.0);
            let want = reference.solve(&rhs).unwrap();
            let size = want.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
            for (x, y) in c.iter().zip(&want) {
                assert!((x - y).abs() <= 1e-12 * size, "{breaks:?}: {x} {y}");
            }
        }
    }

    #[test]
    fn ordered_lu_preserves_first_maximum_pivot_and_known_solution() {
        // A*[1,2,3]=[5,6,8]; the first-column maximum ties in rows1 and2.
        let factor = Lu::new(3, vec![0., 1., 1., 2., 2., 0., 2., 0., 2.]).unwrap();
        assert_eq!(factor.piv[0], 1);
        let result = factor.solve(&[[5.; 4], [6.; 4], [8.; 4]]).unwrap();
        assert_eq!(result, [[1.; 4], [2.; 4], [3.; 4]]);
        assert!(Lu::new(2, vec![1., 1., 1., 1.]).is_err());
        assert!(factor.solve(&[[1.; 4]]).is_err());
        assert!(factor.solve(&[[f64::NAN; 4]; 3]).is_err());
    }

    #[test]
    fn embedding_preserves_homogeneous_values_and_direct_difference_factors() {
        let from = Space::polynomial(1, 0., 1.).unwrap();
        let to = Space::with_breaks(3, &[0., 0.125, 0.5, 1.]).unwrap();
        let values = [[2., 3., 4., 1.], [5., -2., 8., 2.]];
        let embedded = embed(&from, &values, &to).unwrap();
        for t in [0., 0.01, 0.125, 0.5, 0.99, 1.] {
            let before = from.eval(&values, t, 0).unwrap();
            let after = to.eval(&embedded, t, 0).unwrap();
            for (a, b) in before.into_iter().zip(after) {
                assert!((a - b).abs() < 1e-12);
            }
        }
        assert!(embed(&to, &embedded, &from).is_err());
        let from = Space::polynomial(1, -1., 2.).unwrap();
        let tiny = 2.0 - f64::EPSILON;
        let target = Space::with_breaks(1, &[-1., tiny, 2.]).unwrap();
        let source = [[1., 0., 0., 1e12], [2., 0., 0., 1.]];
        let split = embed(&from, &source, &target).unwrap();
        let alpha = (tiny + 1.) / 3.;
        let beta = (2. - tiny) / 3.;
        let want = source[1][3] * alpha + source[0][3] * beta;
        assert_eq!(split[1][3], want);
        assert_ne!(
            split[1][3],
            source[1][3] * alpha + source[0][3] * (1. - alpha)
        );
    }

    #[test]
    fn hostile_space_and_interpolation_requests_are_bounded_refusals() {
        assert!(Space::polynomial(usize::MAX, 0., 1.).is_err());
        assert!(Space::with_breaks(usize::MAX, &[0., 1.]).is_err());
        assert!(Space::new(1, vec![0., 0., 0.5, 0.5, 1., 1.]).is_err());
        assert!(Space::new(1, vec![0., 0., f64::NAN, 1.]).is_err());
        let space = Space::polynomial(3, 0., 1.).unwrap();
        assert!(space.basis(f64::NAN, 0).is_err());
        assert!(space
            .basis(0.5, usize::MAX)
            .unwrap()
            .1
            .iter()
            .all(|&x| x == 0.));
        assert!(Interpolant::new(space.clone(), vec![Cond { t: 0.5, der: 0 }; 4]).is_err());
        assert!(Interpolant::lowest(
            vec![Cond { t: 0.5, der: 0 }; MAX_SPACE_DIMENSION + 1],
            0.,
            1.
        )
        .is_err());
        assert!(space.refined(&vec![0.5; MAX_SPACE_DIMENSION + 1]).is_err());
    }

    fn close_to(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-10
    }

    /// End factors (#24168): each end slope is the factor times the end secant, the slope stays
    /// positive for every factor in `(0, 3]` (through four points the end intervals' change of
    /// speed, positive for factors below 5), factor 1 is [`Monotone::new`] itself, and a factor
    /// out of range or not a number is refused. Through two points both ends are ends: the
    /// slope is positive for any two factors in range but 3 and 3, where it is `3 (1 − 2t)²`
    /// secants, 0 at the midpoint ([`Monotone::with_end_factors`]).
    #[test]
    fn monotone_end_factors_scale_the_end_slopes_and_keep_it_increasing() {
        // uneven data: a steep middle makes the slope beside each end large against its secant
        let (x, y) = (vec![0.0, 0.1, 0.5, 1.0], vec![0.0, 0.02, 0.95, 1.0]);
        let (d0, d2) = (0.02 / 0.1, 0.05 / 0.5);
        for a in [0.1, 0.25, 0.5, 1.0, 2.0, 3.0] {
            for b in [0.1, 1.0, 3.0] {
                let m = Monotone::with_end_factors(x.clone(), y.clone(), [a, b]).unwrap();
                assert!(close_to(m.eval(0.0)[1], a * d0) && close_to(m.eval(1.0)[1], b * d2));
                for (xk, yk) in x.iter().zip(&y) {
                    assert!(close_to(m.eval(*xk)[0], *yk));
                }
                for k in 0..=2000 {
                    let d = m.eval(f64::from(k) / 2000.0)[1];
                    assert!(d > 0.0, "factors {a}, {b}: slope {d} at {k}");
                }
            }
            // two points: both ends are ends; positive but at the corner of the square
            let two = Monotone::with_end_factors(vec![0.0, 1.0], vec![0.0, 1.0], [a, 3.0]).unwrap();
            for k in 0..=200 {
                let t = f64::from(k) / 200.0;
                let d = two.eval(t)[1];
                if a < 3.0 || k != 100 {
                    assert!(d > 0.0, "{a}: slope {d} at {t}");
                } else {
                    assert!(d.abs() < 1e-12, "3 and 3: slope {d} at the midpoint");
                }
                if a == 3.0 {
                    let want = 3.0 * (1.0 - 2.0 * t) * (1.0 - 2.0 * t);
                    assert!((d - want).abs() < 1e-12, "3 and 3: {d} vs {want} at {t}");
                }
            }
        }
        let plain = Monotone::new(x.clone(), y.clone()).unwrap();
        assert_eq!(
            Monotone::with_end_factors(x.clone(), y.clone(), [1.0, 1.0]).unwrap(),
            plain
        );
        for bad in [0.0, -1.0, 3.0 + 1e-9, f64::NAN, f64::INFINITY] {
            assert!(Monotone::with_end_factors(x.clone(), y.clone(), [bad, 1.0]).is_err());
            assert!(Monotone::with_end_factors(x.clone(), y.clone(), [1.0, bad]).is_err());
        }
    }

    /// End factors through four points (#24168 review): the end intervals change speed, so
    /// beside each inner node next to an end the value, slope and second derivative are the
    /// strength-1 function's (`τ(1) = 1`, `τ'(1) = 1`, `τ''(1) = 0`), and the interval between
    /// the inner nodes is the strength-1 cubic itself. Read at `ε = 1e-9` inside the end
    /// interval, where `τ − s`, `τ' − 1` and `τ''` are of order `(ε/h)³`, `(ε/h)²` and `ε/h`
    /// (`h = 0.1` and `0.5`): the second derivatives agree within 1e-5 per unit², where scaling
    /// the end slope alone moves the one beside `x₁` by `2 (σ − 1) m₀ / h₀`, 8 at `σ = 3`.
    #[test]
    fn monotone_end_factors_keep_the_inner_nodes_as_smooth_as_strength_one() {
        let (x, y) = (vec![0.0, 0.1, 0.5, 1.0], vec![0.0, 0.02, 0.95, 1.0]);
        let one = Monotone::new(x.clone(), y.clone()).unwrap();
        let eps = 1e-9;
        for a in [0.1, 0.5, 2.0, 3.0] {
            for b in [0.1, 1.0, 3.0] {
                let m = Monotone::with_end_factors(x.clone(), y.clone(), [a, b]).unwrap();
                for t in [0.1 - eps, 0.5 + eps] {
                    let (f, g) = (m.eval(t), one.eval(t));
                    assert!(
                        (f[0] - g[0]).abs() < 1e-12
                            && (f[1] - g[1]).abs() < 1e-9
                            && (f[2] - g[2]).abs() < 1e-5,
                        "factors {a}, {b} at {t}: {f:?} vs {g:?}"
                    );
                }
                for k in 0..=100 {
                    let t = 0.1 + 0.4 * f64::from(k) / 100.0;
                    assert_eq!(m.eval(t), one.eval(t), "factors {a}, {b} at {t}");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
