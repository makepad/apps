
    use super::*;
    #[test]
    fn unused_initial_and_infinite_controls_follow_upstream() {
        let integrator = OdeIntegrator::default();
        for (accuracy, scale) in [(1e-6, f64::INFINITY), (f64::INFINITY, 1.0)] {
            let mut y = [f64::NAN];
            integrator
                .integrate(
                    &mut y,
                    0.0,
                    1.0,
                    OdeOptions {
                        accuracy,
                        initial_step: 0.1,
                        minimum_step: 0.0,
                        scale: Some(&[scale]),
                        quadrature: false,
                        rounding: None,
                        rate: None,
                    },
                    |_, _, dy| {
                        dy[0] = 1.0;
                        Ok(())
                    },
                )
                .unwrap();
            assert!((y[0] - 1.0).abs() < 1e-14);
        }
        let mut y = [f64::INFINITY];
        assert_eq!(
            integrator
                .integrate(
                    &mut y,
                    2.0,
                    2.0,
                    OdeOptions {
                        accuracy: f64::NAN,
                        initial_step: f64::NAN,
                        minimum_step: f64::NAN,
                        scale: Some(&[f64::NAN]),
                        quadrature: false,
                        rounding: None,
                        rate: None,
                    },
                    |_, _, _| panic!("early return must not evaluate")
                )
                .unwrap(),
            StepCounts::default()
        );
        assert_eq!(y, [f64::INFINITY]);
    }
    #[test]
    fn safety_and_upstream_quirks() {
        let mut y = [7.0];
        let opt = OdeOptions {
            accuracy: 1e-6,
            initial_step: 0.1,
            minimum_step: 0.0,
            scale: None,
            quadrature: false,
            rounding: None,
            rate: None,
        };
        OdeIntegrator::default()
            .integrate(&mut y, 0.0, 1.0, opt, |_, _, dy| {
                dy[0] = 1.0;
                Ok(())
            })
            .unwrap();
        assert!((y[0] - 1.0).abs() < 1e-14); // initial value is deliberately ignored
        let saved = y;
        assert!(OdeIntegrator::default()
            .integrate(&mut y, 0.0, 1.0, opt, |_, _, dy| {
                dy[0] = f64::NAN;
                Ok(())
            })
            .is_err());
        assert_eq!(y, saved);
        assert!(OdeIntegrator::new(u32::MAX, 0.0).is_err());
        assert!(OdeIntegrator::default()
            .integrate(
                &mut vec![0.0; MAX_COMPONENTS + 1],
                0.0,
                1.0,
                opt,
                |_, _, _| Ok(())
            )
            .is_err());
        assert!(integrate(0.0, 1.0, 0.0, |_| Ok(1.0)).is_err());
        assert!(integrate(0.0, 1.0, 1e-6, |_| Err(SolidError::unported(
            "test", "test"
        )))
        .unwrap_err()
        .is_unported());
    }

    /// WR-94 (goldens `mass.integrator` `zero_accuracy_0`, `negative_accuracy_0`,
    /// `evaluator_error_0`): f = 1 over [0, 1] is 1, and an integration that cannot
    /// meet its accuracy, or whose evaluator fails for t >= 0.5, fails with `SM_ERR`.
    /// Pinned v1.0.1 reported 0.0 with success.
    #[test]
    fn wr94_failed_integration_propagates() {
        let k = Kernel::default();
        for bad_accuracy in [0.0, -1.0, -1e-6, f64::NAN] {
            assert!(integrate(0.0, 1.0, bad_accuracy, |_| Ok(1.0)).is_err());
            assert!(integrate_with_kernel(&k, 0.0, 1.0, bad_accuracy, |_| Ok(1.0)).is_err());
        }

        // Evaluator failing partway through [0.0, 1.0] and evaluator returning NaN/Inf.
        let partial_err = |t: f64| {
            if t >= 0.5 {
                Err(SolidError::sm_err("test"))
            } else {
                Ok(0.5 + t)
            }
        };
        assert_eq!(
            integrate(0.0, 1.0, 1e-6, partial_err)
                .unwrap_err()
                .sm_status(),
            Some(crate::error::SM_ERR)
        );
        for non_finite in [f64::NAN, f64::INFINITY] {
            assert_eq!(
                integrate_with_kernel(&k, 0.0, 1.0, 1e-6, |_| Ok(non_finite))
                    .unwrap_err()
                    .sm_status(),
                Some(crate::error::SM_ERR)
            );
        }
        assert!(
            integrate_with_kernel(&k, 0.0, 1.0, 1e-6, |_| Err(SolidError::unported(
                "test", "test"
            )))
            .unwrap_err()
            .is_unported()
        );

        // Degenerate intervals shorter than EFF_ZERO return Ok(0.0) without calling evaluate.
        for (a, b) in [(2.0, 2.0), (2.0, 2.0 + 0.5 * EFF_ZERO)] {
            assert_eq!(
                integrate_with_kernel(&k, a, b, 0.0, |_| {
                    panic!("degenerate interval must not evaluate")
                })
                .unwrap(),
                0.0
            );
        }

        // Valid integrals (including reversed bounds).
        for (a, b, expected) in [(0.0, 1.0, 1.0), (0.0, 2.0, 8.0), (2.0, 0.0, -8.0)] {
            let f = |t: f64| Ok(if expected == 1.0 { 1.0 } else { 3.0 * t * t });
            let v = integrate_with_kernel(&k, a, b, 1e-8, f).unwrap();
            assert!((v - expected).abs() < 1e-12, "{v} vs {expected}");
            assert_eq!(integrate(a, b, 1e-8, f).unwrap(), v);
        }
    }

    /// WR-94: a curve length or surface strip whose span integration fails returns the
    /// failure (pinned v1.0.1: a zero length or area), while valid accuracies give the
    /// analytic values.
    #[test]
    fn wr94_curve_length_and_surface_area_propagate_failure() {
        use crate::curve::curve::Curve;
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::extent2d::Extent2d;
        use crate::math::{Point3, Vec3, PI, SQRT3};
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::sphere::{Sphere, SphereOptions};
        use crate::surface::surface::p1::AreaIntegrand;
        use crate::surface::surface::Surface;

        let k = Kernel::default();

        // Curved B-spline Curve::length (the B-spline of a radius-2 circle, circumference
        // 4 * PI; the circle itself measures in closed form, without the integrator).
        let circle = Curve::from(
            Ellipse::create_canonical_circle(&k, &Axis2Placement::IDENTITY, 2.0, None, None)
                .unwrap()
                .base()
                .clone(),
        );
        let ivl = circle.natural_interval();
        assert!(circle.length(&k, &ivl, 0.0).is_err());
        let len = circle.length(&k, &ivl, 1e-8).unwrap();
        assert!(
            (len - 4.0 * PI).abs() < 1e-7,
            "circle length {len} vs {}",
            4.0 * PI
        );

        // Curved Surface patch via AreaIntegrand::evaluate and outer integrate_with_kernel:
        // a 90 deg x 60 deg patch on a sphere of radius 2 has area PI * sqrt(3).
        let mut sphere = Sphere::new(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 90.0, 60.0),
            2.0,
            SphereOptions::default(),
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let surface = Surface::from(sphere);
        let dom = surface.natural_uv_domain_if_built();
        let mid_u = 0.5 * (dom.min().x + dom.max().x);

        let bad_inner = AreaIntegrand {
            surface: &surface,
            uv_domain: dom,
            iso_curve_accuracy: 0.0,
        };
        assert!(bad_inner.evaluate(&k, mid_u).is_err());
        assert!(
            integrate_with_kernel(&k, dom.min().x, dom.max().x, 1e-6, |u| bad_inner
                .evaluate(&k, u))
            .is_err()
        );

        // Surface evaluator failure (an uninitialised BSplineSurface without a NURB).
        let missing_nurb = Surface::from(BSplineSurface::new());
        let bad_surface = AreaIntegrand {
            surface: &missing_nurb,
            uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            iso_curve_accuracy: 1e-6,
        };
        assert!(bad_surface.evaluate(&k, 0.5).is_err());

        let ok_area = AreaIntegrand {
            surface: &surface,
            uv_domain: dom,
            iso_curve_accuracy: 1e-8,
        };
        assert!(ok_area.evaluate(&k, mid_u).unwrap() > 0.0);
        let area = integrate_with_kernel(&k, dom.min().x, dom.max().x, 1e-6, |u| {
            ok_area.evaluate(&k, u)
        })
        .unwrap();
        let expected_area = PI * SQRT3;
        assert!(
            (area - expected_area).abs() < 1e-5,
            "patch area {area} vs {expected_area}"
        );
    }

    /// An integration's failures name their cause: a non-finite integrand, and a step
    /// control that cannot meet the accuracy (here: below the rounding of the error), each
    /// `SM_ERR` as upstream's.
    #[test]
    fn a_failure_names_its_cause() {
        let options = |accuracy| OdeOptions {
            accuracy,
            initial_step: 0.1,
            minimum_step: 0.0,
            scale: None,
            quadrature: false,
            rounding: None,
            rate: None,
        };
        let mut y = [0.0];
        let nan = OdeIntegrator::default().integrate(&mut y, 0.0, 1.0, options(1e-6), |x, _, d| {
            if let Some(d) = d.first_mut() {
                *d = if x > 0.5 { f64::NAN } else { 1.0 };
            }
            Ok(())
        });
        assert!(
            matches!(
                &nan,
                Err(e) if e.operation() == OP_INTEGRAND
                    && e.sm_status() == Some(crate::error::SM_ERR)
                    && e.mass_failure() == Some(&MassFailure::Integrand)
            ),
            "{nan:?}"
        );
        let mut y = [0.0];
        let tight =
            OdeIntegrator::default().integrate(&mut y, 0.0, 1.0, options(1e-300), |x, _, d| {
                if let Some(d) = d.first_mut() {
                    *d = det::sin(10.0 * x);
                }
                Ok(())
            });
        assert!(
            matches!(
                &tight,
                Err(e) if e.operation() == OP_STEP_CONTROL
                    && e.sm_status() == Some(crate::error::SM_ERR)
                    && e.mass_failure() == Some(&MassFailure::StepControl)
            ),
            "{tight:?}"
        );
    }

    /// The fifth divided difference's weights are zero on polynomials of degree 4 and one
    /// on `s^5` (so the quadrature estimate's are `-1/960` there), and the fifth-order
    /// weights miss `s^5` by `-1/960`.
    #[test]
    fn quadrature_error_constants() {
        let nodes = [0.0, 0.2, 0.3, 0.6, 1.0, 0.875];
        let fifth = [
            37.0 / 378.0,
            0.0,
            250.0 / 621.0,
            125.0 / 594.0,
            0.0,
            512.0 / 1771.0,
        ];
        for power in 0..=5 {
            let d: f64 = DIVIDED_DIFFERENCE_5
                .iter()
                .zip(nodes)
                .map(|(w, c): (&f64, f64)| w * det::powi(c, power))
                .sum();
            let want = if power == 5 { 1.0 } else { 0.0 };
            assert!((d - want).abs() < 1e-9, "s^{power}: {d}");
            let q = weighted(
                QUADRATURE_ERROR_WEIGHTS,
                1.0,
                nodes.map(|c| det::powi(c, power)),
            );
            assert!(
                (q - want * FIFTH_ORDER_ERROR_ON_S5).abs() < 1e-12,
                "s^{power}: {q}"
            );
        }
        let miss: f64 = fifth
            .iter()
            .zip(nodes)
            .map(|(w, c): (&f64, f64)| w * det::powi(c, 5))
            .sum::<f64>()
            - 1.0 / 6.0;
        assert!((miss - FIFTH_ORDER_ERROR_ON_S5).abs() < 1e-15, "{miss}");
    }

    /// `s^5 + a s^4`, with `a` making the embedded estimate exactly zero on `[0, 1]`: one
    /// step is accepted with an error of 1/960 unless the step's divided difference is
    /// read too.
    #[test]
    fn a_quadrature_step_is_not_accepted_on_a_blind_embedded_estimate() {
        let nodes = [0.0, 0.2, 0.3, 0.6, 1.0, 0.875];
        let on = |power: i32| -> f64 {
            EMBEDDED_ERROR_WEIGHTS
                .iter()
                .zip(nodes)
                .map(|(w, c): (&f64, f64)| w * det::powi(c, power))
                .sum()
        };
        let a = -on(5) / on(4);
        let exact = 1.0 / 6.0 + a / 5.0;
        let run = |quadrature: bool| {
            let mut y = [0.0];
            OdeIntegrator::default()
                .integrate(
                    &mut y,
                    0.0,
                    1.0,
                    OdeOptions {
                        accuracy: 1e-6,
                        initial_step: 1.0,
                        minimum_step: 0.0,
                        scale: Some(&[1.0]),
                        quadrature,
                        rounding: None,
                        rate: None,
                    },
                    |t, _, dy| {
                        dy[0] = det::powi(t, 5) + a * det::powi(t, 4);
                        Ok(())
                    },
                )
                .unwrap();
            y[0] - exact
        };
        let blind = run(false);
        assert!((blind + 1.0 / 960.0).abs() < 1e-12, "{blind}");
        let error = run(true);
        assert!(error.abs() <= 1e-6, "{error}");
    }

    /// A rate that is NaN, infinite or negative is refused before the integrand is
    /// evaluated, and nothing is written.
    #[test]
    fn a_rate_that_is_not_a_finite_nonnegative_number_is_refused() {
        for rate in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -1.0,
            -f64::MIN_POSITIVE,
        ] {
            let mut y = [0.0];
            let result = OdeIntegrator::default().integrate(
                &mut y,
                0.0,
                1.0,
                OdeOptions {
                    accuracy: 1e-6,
                    initial_step: 0.1,
                    minimum_step: 0.0,
                    scale: None,
                    quadrature: true,
                    rounding: None,
                    rate: Some(rate),
                },
                |_, _, _| panic!("a refused control must not evaluate"),
            );
            assert!(result.is_err(), "rate {rate} was accepted");
            assert_eq!(y, [0.0], "rate {rate} wrote the result");
        }
    }

    /// The integral of `t^4` over `[0, 1]` is 1/5 and `|y'|` integrates to the same, so
    /// with `rate = 1/5` the steps' errors may sum to at most
    /// `accuracy * (rate * 1 + 1/5)`: the bound `rate` documents, held at every accuracy
    /// however many steps it takes.
    #[test]
    fn a_rate_holds_the_steps_errors_to_the_accuracy_over_the_whole_range() {
        for accuracy in [1e-4, 1e-6, 1e-8, 1e-10] {
            let mut y = [0.0];
            let counts = OdeIntegrator::default()
                .integrate(
                    &mut y,
                    0.0,
                    1.0,
                    OdeOptions {
                        accuracy,
                        initial_step: 0.5,
                        minimum_step: 0.0,
                        scale: None,
                        quadrature: true,
                        rounding: None,
                        rate: Some(0.2),
                    },
                    |t, _, dy| {
                        dy[0] = det::powi(t, 4);
                        Ok(())
                    },
                )
                .unwrap();
            let error = (y[0] - 0.2).abs();
            assert!(
                error <= accuracy * (0.2 + 0.2),
                "accuracy {accuracy}: error {error:e}, {counts:?}"
            );
        }
    }

    /// `rate` on closed forms, as the curve length uses it: a range cut into `n` equal
    /// pieces, each integrated to half the accuracy with the range's mean as its rate.
    /// Each step is held to half the accuracy relative to its share of the range plus
    /// its own increment, shares that add up to twice the integral, so the pieces' sum is
    /// within the accuracy of the whole integral however many pieces and steps there are.
    #[test]
    fn a_rate_holds_a_range_cut_into_pieces_to_the_accuracy_of_the_whole() {
        use core::f64::consts::PI;
        type Case = (fn(f64) -> f64, f64, f64, f64);
        let cases: [Case; 3] = [
            // e^t on [0, 4]: e^4 - 1
            (det::exp, 0.0, 4.0, det::exp(4.0_f64) - 1.0),
            // Runge's 1 / (1 + 25 t^2) on [-1, 1]: 2/5 atan 5
            (
                |t| 1.0 / (1.0 + 25.0 * t * t),
                -1.0,
                1.0,
                0.4 * det::atan(5.0_f64),
            ),
            // 2 + sin 20t on [0, pi]: 2 pi (the sine's ten periods cancel)
            (|t| 2.0 + det::sin(20.0 * t), 0.0, PI, 2.0 * PI),
        ];
        for (g, a, b, exact) in cases {
            let rate = exact / (b - a);
            for accuracy in [1e-4, 1e-6, 1e-8, 1e-10] {
                for n in [1_u32, 8, 64] {
                    let piece = (b - a) / f64::from(n);
                    let mut sum = 0.0;
                    for j in 0..n {
                        let x1 = a + f64::from(j) * piece;
                        let x2 = if j + 1 == n { b } else { x1 + piece };
                        let mut y = [0.0];
                        OdeIntegrator::default()
                            .integrate(
                                &mut y,
                                x1,
                                x2,
                                OdeOptions {
                                    accuracy: accuracy / 2.0,
                                    initial_step: (x2 - x1) / 10.0,
                                    minimum_step: (x2 - x1) / 1e8,
                                    scale: None,
                                    quadrature: true,
                                    rounding: None,
                                    rate: Some(rate),
                                },
                                |t, _, dy| {
                                    dy[0] = g(t);
                                    Ok(())
                                },
                            )
                            .unwrap();
                        sum += y[0];
                    }
                    let error = (sum - exact).abs() / exact;
                    assert!(
                        error <= accuracy,
                        "[{a}, {b}] in {n} pieces at {accuracy:e}: {sum} against {exact}, \
                         relative error {error:e}"
                    );
                }
            }
        }
    }

    /// The final step's last node is the interval's end itself: `-0.1 + (0.3 - -0.1)`
    /// rounds to `0.30000000000000004`, past the end, where an integrand whose end is a
    /// knot (a curve's span, a face's iso-u piece) would read the span beyond it. Every
    /// node lies within `[x1, x2]`, and the step that ends the integration ends at `x2`.
    #[test]
    fn the_final_step_ends_at_the_interval_end_exactly() {
        let (x1, x2) = (-0.1_f64, 0.3_f64);
        assert!(x1 + (x2 - x1) > x2);
        for (a, b) in [(x1, x2), (x2, x1)] {
            let mut y = [0.0];
            let mut outside = Vec::new();
            let mut at_end = false;
            OdeIntegrator::default()
                .integrate(
                    &mut y,
                    a,
                    b,
                    OdeOptions {
                        accuracy: 1e-9,
                        // one step over the whole interval: its h is clamped to b - a
                        initial_step: 1.0,
                        minimum_step: 0.0,
                        scale: None,
                        quadrature: true,
                        rounding: None,
                        rate: None,
                    },
                    |t, _, dy| {
                        if !(x1 <= t && t <= x2) {
                            outside.push(t);
                        }
                        at_end |= t == b;
                        dy[0] = 1.0;
                        Ok(())
                    },
                )
                .unwrap();
            assert!(
                outside.is_empty(),
                "nodes outside [{x1}, {x2}]: {outside:?}"
            );
            assert!(at_end, "no node at the end {b}");
            assert!((y[0] - (b - a)).abs() <= 1e-15, "{}", y[0]);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
