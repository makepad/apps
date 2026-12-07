
    use super::*;
    use crate::develop::chart::Chart;
    use crate::develop::edge::FlatSpan;
    use crate::develop::DevelopFailure;
    use crate::eval::{Curve2, Frame, Surface};
    use crate::kernel::Kernel;
    use crate::math::{det, Vec2};
    use crate::nurbs::math::gamma;

    fn std_frame() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    fn cone(radius_at_origin: f64, half_angle: f64) -> Surface {
        Surface::Cone {
            frame: std_frame(),
            radius_at_origin,
            half_angle,
        }
    }

    fn seg(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        }
    }

    /// The span holding `t`.
    fn span_at(spans: &[FlatSpan], t: f64) -> &FlatSpan {
        spans
            .iter()
            .find(|s| s.t[0] <= t && t <= s.t[1])
            .expect("a span holds t")
    }

    fn at(spans: &[FlatSpan], t: f64) -> Vec2 {
        span_at(spans, t).point(t)
    }

    /// The reference's own rounding of a rounded chart point, as `edge.rs` takes it.
    fn g64() -> f64 {
        gamma(64)
    }

    /// The spans join end to end over the whole knot range, and each lies within its bound of the
    /// chart's image of `gamma` at 65 parameters, within `slack` of the bound.
    fn assert_followed(
        chart: &Chart,
        spans: &[FlatSpan],
        gamma_of: impl Fn(f64) -> [f64; 2],
        slack: f64,
    ) {
        assert_eq!(spans.first().expect("a span").t[0], 0.0);
        assert_eq!(spans.last().expect("a span").t[1], 1.0);
        for pair in spans.windows(2) {
            let gap = (pair[0].p[1] - pair[1].p[0]).length();
            assert!(gap <= 2.0 * pair[0].bound.max(pair[1].bound), "gap {gap}");
        }
        for j in 0..=64 {
            let t = f64::from(j) / 64.0;
            let want = chart.point(gamma_of(t)).expect("the image is on the cone");
            let err = (at(spans, t) - want).length();
            assert!(err <= span_at(spans, t).bound + slack, "t {t}: err {err}");
        }
    }

    /// A spiral: the straight pcurve (0,0)->(1,1) on cone(1, 0.4), depth 0. One span within
    /// `1e-3`, two within `1e-4`; their bounds are the Hermite remainder's closed form.
    #[test]
    fn a_spiral_is_followed_within_its_closed_form_bound() {
        let k = Kernel::default();
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let pc = seg([0.0, 0.0], [1.0, 1.0]);
        let (s, tn) = (det::sin(0.4), det::tan(0.4));
        let (dphi, drho, rho1) = (s, tn / s, (1.0 + tn) / s);
        let m4 = dphi * dphi * dphi * (dphi * dphi * rho1 * rho1 + 16.0 * drho * drho).sqrt();

        let (spans, largest) = develop_cone_edge(&k, &chart, &pc, 1e-3).unwrap();
        assert_eq!(spans.len(), 1);
        let want = m4 / 384.0;
        assert!(
            largest >= want && largest <= want * (1.0 + 1e-8),
            "bound {largest} vs {want}"
        );
        for j in 0..=8 {
            let t = f64::from(j) / 8.0;
            let want = chart.point([t, t]).unwrap();
            let err = (at(&spans, t) - want).length();
            assert!(err <= spans[0].bound + g64() * rho1, "t {t}: err {err}");
        }

        let (spans, _) = develop_cone_edge(&k, &chart, &pc, 1e-4).unwrap();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].t, [0.0, 0.5]);
        assert_eq!(spans[1].t, [0.5, 1.0]);
        let want = m4 / 384.0 / 16.0;
        let b = spans[1].bound;
        assert!(b >= want && b <= want * (1.0 + 1e-8), "bound {b} vs {want}");
    }

    /// A spiral's flat rate is the curve's speed, `|c'|^2 = rd^2 u'^2 + v'^2 / cos^2 a` at each
    /// end, with `rd = r + depth cos a` (the neutral cone's first fundamental form).
    #[test]
    fn a_spirals_rate_is_the_curves_speed() {
        let k = Kernel::default();
        let pc = seg([0.0, 0.0], [1.0, 1.0]);
        let (c, tn) = (det::cos(0.4), det::tan(0.4));
        let sec2 = 1.0 / (c * c);
        for depth in [0.0, 0.25] {
            let chart = Chart::of(&cone(1.0, 0.4), depth).unwrap();
            let (spans, _) = develop_cone_edge(&k, &chart, &pc, 1e-4).unwrap();
            let rd0 = 1.0 + depth * c;
            let rd1 = 1.0 + tn + depth * c;
            let speed0 = spans[0].d[0].length();
            let speed1 = spans.last().expect("a span").d[1].length();
            assert!((speed0 - (rd0 * rd0 + sec2).sqrt()).abs() <= g64() * 4.0);
            assert!((speed1 - (rd1 * rd1 + sec2).sqrt()).abs() <= g64() * 4.0);
        }
    }

    /// A quadratic spline pcurve on cone(1, 0.4), at depths 0 and 0.25: followed within `1e-6`.
    #[test]
    fn a_spline_edge_on_a_cone_is_followed() {
        let k = Kernel::default();
        let pc = Curve2::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]],
        };
        let gamma_of = |t: f64| [2.0 * t, 2.0 * t * (1.0 - t)];
        for depth in [0.0, 0.25] {
            let chart = Chart::of(&cone(1.0, 0.4), depth).unwrap();
            let (spans, largest) = develop_cone_edge(&k, &chart, &pc, 1e-6).unwrap();
            assert!(largest <= 1e-6);
            assert_followed(&chart, &spans, gamma_of, g64() * 8.0);
        }
    }

    /// A rational quadratic pcurve on cone(1, 0.4), followed within `1e-6`.
    #[test]
    fn a_rational_edge_on_a_cone_is_followed() {
        let k = Kernel::default();
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let pc = Curve2::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![[0.2, 0.2, 1.0], [0.8 * w, 0.2 * w, w], [0.8, 0.8, 1.0]],
        };
        let gamma_of = |t: f64| {
            let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * w, t * t);
            let den = a + b + c;
            [
                (a * 0.2 + b * 0.8 + c * 0.8) / den,
                (a * 0.2 + b * 0.2 + c * 0.8) / den,
            ]
        };
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let (spans, largest) = develop_cone_edge(&k, &chart, &pc, 1e-6).unwrap();
        assert!(largest <= 1e-6);
        assert_followed(&chart, &spans, gamma_of, g64() * 8.0);
    }

    /// An edge ending at the apex of cone(0, 0.4) ends at the flat's origin; at a depth that puts
    /// its end past the neutral apex it is refused.
    #[test]
    fn an_edge_to_the_apex_ends_at_the_flat_origin() {
        let k = Kernel::default();
        let pc = Curve2::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![[0.0, 2.0], [0.5, 1.0], [0.3, 0.0]],
        };
        let chart = Chart::of(&cone(0.0, 0.4), 0.0).unwrap();
        let (spans, _) = develop_cone_edge(&k, &chart, &pc, 1e-6).unwrap();
        let last = spans.last().expect("a span");
        assert!(last.p[1].length() <= last.bound);

        let past = Chart::of(&cone(0.0, 0.4), -0.1).unwrap();
        let e = develop_cone_edge(&k, &past, &pc, 1e-6).unwrap_err();
        assert!(matches!(
            e.develop_failure(),
            Some(DevelopFailure::PastApex { .. })
        ));
    }

    /// An edge that runs behind the source cone's apex is refused, whatever the target.
    #[test]
    fn an_edge_behind_the_apex_is_refused() {
        let k = Kernel::default();
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let e = develop_cone_edge(&k, &chart, &seg([0.0, 0.0], [1.0, -4.0]), 1e-3).unwrap_err();
        assert!(matches!(
            e.develop_failure(),
            Some(DevelopFailure::BehindApex { .. })
        ));
    }

    /// A target that is not a positive finite number, a pcurve with a NaN control, and a target
    /// no span can meet are refused with their own failures.
    #[test]
    fn what_cannot_be_followed_is_refused() {
        let k = Kernel::default();
        let chart = Chart::of(&cone(1.0, 0.4), 0.0).unwrap();
        let pc = seg([0.0, 0.0], [1.0, 1.0]);
        for bad in [0.0, f64::NAN] {
            let e = develop_cone_edge(&k, &chart, &pc, bad).unwrap_err();
            assert_eq!(e.develop_failure(), Some(&DevelopFailure::NotFinite));
        }
        let e = develop_cone_edge(&k, &chart, &pc, 1e-300).unwrap_err();
        assert!(matches!(
            e.develop_failure(),
            Some(DevelopFailure::NotCertified { bound, target, .. })
                if *bound > 1e-300 && *target == 1e-300
        ));
        let nan = seg([0.0, 0.0], [f64::NAN, 1.0]);
        let e = develop_cone_edge(&k, &chart, &nan, 1e-3).unwrap_err();
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::NotSpline));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
