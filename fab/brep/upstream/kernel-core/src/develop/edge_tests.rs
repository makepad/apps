
    use super::*;
    use crate::develop::chart::Chart;
    use crate::develop::flat::certify_flat;
    use crate::develop::test_surfaces::*;
    use crate::develop::DevelopFailure;
    use crate::eval::{Curve2, Frame, Surface};
    use crate::kernel::Kernel;
    use crate::math::det;
    use std::f64::consts::{FRAC_PI_2, PI, SQRT_2};

    const TARGET: f64 = 1e-6;

    fn unit() -> [[f64; 2]; 2] {
        [[0.0, 1.0], [0.0, 1.0]]
    }

    fn line(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        }
    }

    fn start() -> Pose {
        Pose::at(Vec2::ZERO, 0.0)
    }

    fn std_frame() -> Frame {
        Frame {
            origin: [0.0, 0.0, 0.0],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }

    /// The roundings a reference value of these tests is computed with, at most (a few dozen
    /// operations each): it lies within `gamma(REFERENCE_ROUNDINGS)` of its size of the exact value.
    const REFERENCE_ROUNDINGS: usize = 64;

    /// How far the developed edge may be from a closed-form reference of size `x`: the edge's
    /// certified bound plus the reference's own rounding.
    fn tol(e: &DevelopedEdge, x: f64) -> f64 {
        e.bound + gamma(REFERENCE_ROUNDINGS) * x.abs().max(1.0)
    }

    fn end_point(e: &DevelopedEdge) -> Vec2 {
        e.spans.last().unwrap().p[1]
    }

    /// The end heads at `angle`, given within `slack` of its exact value: each enclosure of the
    /// direction holds `cos`/`sin` of it, widened by that slack and the reference's rounding.
    fn heads_at(e: &DevelopedEdge, angle: f64, slack: f64) -> bool {
        let [dx, dy] = e.end.direction;
        let room = slack + gamma(REFERENCE_ROUNDINGS);
        // The direction is enclosed as tightly as the target the edge was certified to.
        let fits = |d: Ivl, v: f64| d.lo - room <= v && v <= d.hi + room && d.hi - d.lo <= TARGET;
        fits(dx, det::cos(angle)) && fits(dy, det::sin(angle))
    }

    /// A cross-check by quadrature, not a closed form: composite Simpson's rule with 4000
    /// intervals, and the size of its error estimated by its difference from 2000 intervals
    /// (Richardson: the error of the finer is about a fifteenth of that difference; the whole
    /// difference is taken).
    fn simpson_checked(f: impl Fn(f64) -> f64 + Copy, a: f64, b: f64) -> (f64, f64) {
        let fine = simpson(f, a, b, 4000);
        (fine, (fine - simpson(f, a, b, 2000)).abs())
    }

    fn simpson(f: impl Fn(f64) -> f64, a: f64, b: f64, n: u32) -> f64 {
        let h = (b - a) / f64::from(n);
        let mut sum = f(a) + f(b);
        for i in 1..n {
            let w = if i % 2 == 1 { 4.0 } else { 2.0 };
            sum += w * f(a + h * f64::from(i));
        }
        sum * h / 3.0
    }

    fn rotate(v: Vec2, angle: f64) -> Vec2 {
        let (s, c) = (det::sin(angle), det::cos(angle));
        Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
    }

    fn v3(x: f64, y: f64, z: f64) -> V3<Ivl> {
        V3 {
            x: Ivl::from(x),
            y: Ivl::from(y),
            z: Ivl::from(z),
        }
    }

    /// A start direction box of `[0, 0]` holds no unit vector: refused, not walked as a collapsed edge.
    #[test]
    fn a_start_direction_holding_no_unit_vector_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let pc = line([0.0, 0.0], [1.0, 1.0]);
        let zero = Ivl::from(0.0);
        let pose = Pose {
            point: [zero, zero],
            direction: [zero, zero],
        };
        let refused = develop_edge(&k, &flat, 0.0, &pc, [0.0, 1.0], &pose, TARGET).unwrap_err();
        assert_eq!(
            refused.develop_failure(),
            Some(&DevelopFailure::NoUnitDirection)
        );
    }

    #[test]
    fn a_right_cone_developed_as_a_spline_is_its_closed_form() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        for depth in [0.0, 0.1] {
            let pc = line([0.0, 0.0], [1.0, 1.0]);
            let e = develop_edge(&k, &flat, depth, &pc, [0.0, 1.0], &start(), TARGET).unwrap();
            let cone = Surface::Cone {
                frame: std_frame(),
                radius_at_origin: 1.0,
                half_angle: 0.4,
            };
            let chart = Chart::of(&cone, depth).unwrap();
            let angle = |t: f64| {
                det::atan2(
                    2.0 * W * t * (1.0 - t) + t * t,
                    (1.0 - t) * (1.0 - t) + 2.0 * W * t * (1.0 - t),
                )
            };
            let g = |t: f64| chart.point([angle(t), 2.0 * t]).unwrap();
            let tan = |t: f64| {
                let j = chart.jacobian([angle(t), 2.0 * t]).unwrap();
                j[0] * SQRT_2 + j[1] * 2.0
            };
            let t0 = tan(0.0);
            let a0 = det::atan2(t0.y, t0.x);
            let want = |t: f64| rotate(g(t) - g(0.0), -a0);
            assert!(e.bound <= TARGET);
            for span in &e.spans {
                let [s0, s1] = span.t;
                for t in [s0, 0.5 * (s0 + s1), s1] {
                    assert!((span.point(t) - want(t)).length() <= tol(&e, 1.0));
                }
            }
            let t1 = tan(1.0);
            assert!(heads_at(&e, det::atan2(t1.y, t1.x) - a0, 0.0));
        }
    }

    #[test]
    fn an_oblique_cone_develops_about_its_apex() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &oblique_cone(), unit()).unwrap();
        let pc = line([0.0, 0.0], [1.0, 0.0]);
        let e = develop_edge(&k, &flat, 0.0, &pc, [0.0, 1.0], &start(), TARGET).unwrap();
        let r = |p: f64| [2.0 * det::cos(p) - 1.5, 2.0 * det::sin(p), -4.0];
        let rd = |p: f64| [-2.0 * det::sin(p), 2.0 * det::cos(p), 0.0];
        let len = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let dotp = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let l = |p: f64| len(r(p));
        let x = |p: f64| len(cross(r(p), rd(p)));
        // A cross-check by quadrature: the apex angle psi has no closed form here.
        let (psi, psi_err) = simpson_checked(|p| x(p) / (l(p) * l(p)), 0.0, FRAC_PI_2);
        let (l0, l1) = (l(0.0), l(FRAC_PI_2));
        let chord = (l0 * l0 + l1 * l1 - 2.0 * l0 * l1 * det::cos(psi)).sqrt();
        let dir = |p: f64| det::atan2(x(p) / l(p), dotp(r(p), rd(p)) / l(p));
        let turn = psi + dir(FRAC_PI_2) - dir(0.0);
        // The chord moves with psi by at most l0 l1 / chord per radian.
        let chord_err = l0 * l1 / chord * psi_err;
        assert!(e.bound <= TARGET);
        assert!((end_point(&e).length() - chord).abs() <= tol(&e, chord) + chord_err);
        assert!(heads_at(&e, turn, psi_err));
    }

    #[test]
    fn a_cylinder_over_an_ellipse_unrolls_to_its_arc_length() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &elliptic_cylinder(), unit()).unwrap();
        // The complete elliptic integral E(m) by the arithmetic-geometric mean (Abramowitz and Stegun 17.6).
        let ellip = |m: f64| {
            let (mut a, mut b, mut c) = (1.0, (1.0 - m).sqrt(), m.sqrt());
            let mut p = 0.5;
            let mut s = c * c / 2.0;
            for _ in 0..40 {
                if c == 0.0 {
                    break;
                }
                let (na, nb, nc) = ((a + b) / 2.0, (a * b).sqrt(), (a - b) / 2.0);
                a = na;
                b = nb;
                c = nc;
                p *= 2.0;
                s += p * c * c;
            }
            PI / (2.0 * a) * (1.0 - s)
        };
        let per = 3.0 * ellip(1.0 - 4.0 / 9.0);

        let section = develop_edge(
            &k,
            &flat,
            0.0,
            &line([0.0, 0.0], [1.0, 0.0]),
            [0.0, 1.0],
            &start(),
            TARGET,
        )
        .unwrap();
        let end = end_point(&section);
        assert!((end.x - per).abs() <= tol(&section, per));
        assert!(end.y.abs() <= tol(&section, 0.0));
        assert!(heads_at(&section, 0.0, 0.0));

        let diagonal = develop_edge(
            &k,
            &flat,
            0.0,
            &line([0.0, 0.0], [1.0, 1.0]),
            [0.0, 1.0],
            &start(),
            TARGET,
        )
        .unwrap();
        let chord = det::hypot(per, 5.0);
        assert!((end_point(&diagonal).length() - chord).abs() <= tol(&diagonal, chord));
        assert!(heads_at(
            &diagonal,
            det::atan2(5.0, 3.0 * SQRT_2) - det::atan2(5.0, 2.0 * SQRT_2),
            0.0
        ));
    }

    #[test]
    fn a_tangent_developable_develops_with_its_edge_of_regression() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &tangent_developable(0.5, 1.5), unit()).unwrap();
        let pc = line([0.0, 0.5], [1.0, 0.5]);
        let e = develop_edge(&k, &flat, 0.0, &pc, [0.0, 1.0], &start(), TARGET).unwrap();
        let th = |u: f64| SQRT_2 * det::atan(SQRT_2 * u);
        let a = |u: f64| 1.0 + 2.0 * u * u + 4.0 * u;
        let turn_total = (th(1.0) + det::atan2(2.0, a(1.0))) - (th(0.0) + det::atan2(2.0, a(0.0)));
        let rate = |u: f64| {
            let (s, c) = (det::sin(th(u)), det::cos(th(u)));
            (a(u) * c - 2.0 * s, a(u) * s + 2.0 * c)
        };
        // The turn is closed form; the end point is a cross-check by quadrature.
        let (sx, ex) = simpson_checked(|u| rate(u).0, 0.0, 1.0);
        let (sy, ey) = simpson_checked(|u| rate(u).1, 0.0, 1.0);
        let a0 = det::atan2(2.0, 1.0);
        let turned = rotate(Vec2::new(sx, sy), -a0);
        let want = Vec2::new(turned.x, -turned.y);
        assert!(e.bound <= TARGET);
        assert!(heads_at(&e, -turn_total, 0.0));
        assert!((end_point(&e) - want).length() <= tol(&e, want.length()) + det::hypot(ex, ey));
    }

    #[test]
    fn a_curve_across_a_quarter_line_is_developed_through_it() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &half_cone(), [[0.0, 2.0], [0.0, 1.0]]).unwrap();
        let pc = line([0.5, 0.25], [1.5, 0.75]);
        let e = develop_edge(&k, &flat, 0.0, &pc, [0.0, 1.0], &start(), TARGET).unwrap();
        let ra = (1.0 + 0.5 * det::tan(0.4)) / det::sin(0.4);
        let rb = (1.0 + 1.5 * det::tan(0.4)) / det::sin(0.4);
        let chord =
            (ra * ra + rb * rb - 2.0 * ra * rb * det::cos(FRAC_PI_2 * det::sin(0.4))).sqrt();
        assert!(e.bound <= TARGET);
        assert!((end_point(&e).length() - chord).abs() <= tol(&e, chord));
        for pair in e.spans.windows(2) {
            assert_eq!(pair[0].p[1], pair[1].p[0]);
            assert_eq!(pair[0].t[1], pair[1].t[0]);
        }
        // The crossing of u = 1, at t = 1/2, lies inside one span: the sliver. Its width follows
        // from the enclosure of u(t) = 0.5 + t the cut reads (`curve_derivs_over` at a point), not
        // from a count of its steps: where the enclosure at t is W wide and u' = 1, u holds 1 only
        // for t within W of 1/2, and the bisection stops one ulp of 1/2 past it at each end. So the
        // sliver is at most 2 W + eps wide, W the widest of the enclosures at its ends and at 1/2.
        let sliver = e.spans.iter().find(|s| s.t[0] < 0.5 && 0.5 < s.t[1]);
        let pc = NurbsCurve {
            p: 1,
            n: 2,
            u: vec![0.0, 0.0, 1.0, 1.0],
            pw: vec![0.5, 0.25, 0.0, 1.0, 1.5, 0.75, 0.0, 1.0],
        };
        let width = |t: f64| {
            let x = curve_derivs_over(&pc, Ivl::from(t), 0, Some(1)).unwrap()[0].x;
            x.hi - x.lo
        };
        let span = sliver.expect("a sliver about t = 1/2");
        let w = width(span.t[0]).max(width(span.t[1])).max(width(0.5));
        assert!(
            span.t[1] - span.t[0] <= 2.0 * w + f64::EPSILON,
            "{span:?}, enclosure {w}"
        );
    }

    #[test]
    fn a_curve_through_a_knot_corner_is_developed_through_it() {
        // The line crosses u = 1 and v = 1/2 at once: its sliver reaches the four cells about the
        // corner, and the end is the cone's closed form, as across the quarter line alone.
        let k = Kernel::default();
        let flat = certify_flat(&k, &half_cone_cut_in_v(), [[0.0, 2.0], [0.0, 1.0]]).unwrap();
        let pc = line([0.5, 0.25], [1.5, 0.75]);
        let e = develop_edge(&k, &flat, 0.0, &pc, [0.0, 1.0], &start(), TARGET).unwrap();
        let ra = (1.0 + 0.5 * det::tan(0.4)) / det::sin(0.4);
        let rb = (1.0 + 1.5 * det::tan(0.4)) / det::sin(0.4);
        let chord =
            (ra * ra + rb * rb - 2.0 * ra * rb * det::cos(FRAC_PI_2 * det::sin(0.4))).sqrt();
        assert!(e.bound <= TARGET);
        assert!((end_point(&e).length() - chord).abs() <= tol(&e, chord));
    }

    #[test]
    fn a_curve_past_the_surfaces_knots_is_refused() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &half_cone(), [[0.0, 2.0], [0.0, 1.0]]).unwrap();
        let err = develop_edge(
            &k,
            &flat,
            0.0,
            &line([2.5, 0.25], [3.0, 0.75]),
            [0.0, 1.0],
            &start(),
            TARGET,
        )
        .unwrap_err();
        assert!(
            matches!(
                err.develop_failure(),
                Some(DevelopFailure::OffSurface { .. })
            ),
            "{err:?}"
        );
    }

    #[test]
    fn a_bound_is_summed_upward() {
        // 1 + 1e-17 rounds to 1 to nearest; a bound must not sit below its terms' exact sum.
        assert!(bound_sum(&[1.0, 1e-17]) > 1.0);
        assert!(bound_sum(&[0.25, 0.25]) >= 0.5);
        assert!(bound_sum(&[f64::NAN, 1.0]).is_nan());
    }

    #[test]
    fn a_call_that_fails_keeps_its_error() {
        // Only an enclosure that holds zero speed or normal is Singular; a refusal of another
        // kind behind a jet is returned as it is.
        let other = SolidError::develop("develop::test", DevelopFailure::NotSpline);
        match sure::<()>(Err(other)) {
            Err(Halt::Error(e)) => {
                assert_eq!(e.develop_failure(), Some(&DevelopFailure::NotSpline));
            }
            Err(Halt::Fail(f)) => panic!("mapped to {f:?}"),
            Ok(()) => panic!("an error became Ok"),
        }
    }

    #[test]
    fn the_refusals_name_their_reason() {
        let k = Kernel::default();
        let developable = certify_flat(&k, &tangent_developable(0.0, 1.0), unit()).unwrap();
        let err = develop_edge(
            &k,
            &developable,
            0.0,
            &line([0.0, 0.0], [1.0, 0.0]),
            [0.0, 1.0],
            &start(),
            TARGET,
        )
        .unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::Singular { .. })
        ));

        let cone = certify_flat(&k, &right_cone(), unit()).unwrap();
        let err = develop_edge(
            &k,
            &cone,
            -1.2,
            &line([0.0, 0.0], [1.0, 1.0]),
            [0.0, 1.0],
            &start(),
            TARGET,
        )
        .unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::PastFocal { .. })
        ));

        let target = 1e-9;
        let err = read_edge(&k, &cone, 0.0, &line([0.0, 0.0], [1.0, 1.0]), [0.0, 1.0])
            .unwrap()
            .develop_to(&k, &start(), target, 5)
            .unwrap_err();
        match err.develop_failure() {
            Some(DevelopFailure::NotCertified {
                target: t, bound, ..
            }) => {
                assert_eq!(*t, target);
                assert!(*bound > target);
            }
            other => panic!("expected NotCertified, got {other:?}"),
        }

        let half = certify_flat(&k, &half_cone(), unit()).unwrap();
        let err = develop_edge(
            &k,
            &half,
            0.0,
            &line([0.5, 0.25], [1.5, 0.75]),
            [0.0, 1.0],
            &start(),
            TARGET,
        )
        .unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::OffSurface { .. })
        ));

        let err = develop_edge(
            &k,
            &cone,
            0.0,
            &line([0.0, 0.0], [1.0, 1.0]),
            [0.0, 1.0],
            &start(),
            f64::NAN,
        )
        .unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::NotFinite)
        ));

        let knots_only = Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0],
            points: vec![[0.0, 0.0], [1.0, 1.0]],
        };
        let err =
            develop_edge(&k, &cone, 0.0, &knots_only, [0.0, 1.0], &start(), TARGET).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::NotSpline)
        ));
    }

    #[test]
    fn a_turn_is_the_angle_about_the_normal() {
        // An enclosure's relative width adds over every factor of a product or a quotient, each
        // rounded Ivl step adding at most 2 eps. sin = N / D:
        //   N = n . (a x b): the cross product's product and difference 2, n's product 1, two sums 2: 5
        //   each length sqrt(v . v): a product and two sums 3, the root 1 (at its input's full
        //     width; halving it would give 16.5, the upper bound keeps the larger): 4, three: 12
        //   D = la lb ln: 12 + two products 2: 14
        //   N / D, a division as two steps: the reciprocal 1, the product 1, with N's 5: 14 + 7 = 21
        const OPS: i32 = 21;
        let a = v3(1.0, 0.0, 0.0);
        let b = v3(0.0, 2.0, 0.0);
        let rel = crate::math::det::powi(1.0 + 2.0 * f64::EPSILON, OPS) - 1.0;
        let holds = |x: Ivl, exact: f64| {
            x.lo <= exact && exact <= x.hi && x.hi - x.lo <= 2.0 * rel * exact.abs().max(1.0)
        };
        let up = turn(a, b, v3(0.0, 0.0, 3.0));
        assert!(holds(up[0], 0.0) && holds(up[1], 1.0), "{up:?}");
        let down = turn(a, b, v3(0.0, 0.0, -3.0));
        assert!(holds(down[0], 0.0) && holds(down[1], -1.0), "{down:?}");
    }

    /// An edge read once develops from a pose as `develop_edge` does.
    #[test]
    fn an_edge_read_once_develops_as_develop_edge() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let pc = line([0.1, 0.2], [0.9, 0.8]);
        for depth in [0.0, 0.25] {
            let read = read_edge(&k, &flat, depth, &pc, [0.0, 1.0]).unwrap();
            let once = read.develop(&k, &start(), TARGET).unwrap();
            let direct = develop_edge(&k, &flat, depth, &pc, [0.0, 1.0], &start(), TARGET).unwrap();
            assert_eq!(once, direct);
        }
    }

    /// An edge's end frames are its rate and the surface normal at each end (the cone's
    /// S(0, v) = (1 + 2 v tan AL, 0, 2 v) at v = 1/2 has rate (tan AL, 0, 1)).
    #[test]
    fn an_edges_end_frames_are_its_rate_and_the_normal() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let read = read_edge(&k, &flat, 0.0, &line([0.0, 0.25], [0.0, 0.75]), [0.0, 1.0]).unwrap();
        let [first, last] = read.frames().unwrap();
        let (tan, cos, sin) = (
            crate::math::det::tan(0.4),
            crate::math::det::cos(0.4),
            crate::math::det::sin(0.4),
        );
        for frame in [first, last] {
            let encloses =
                |x: Ivl, exact: f64| x.lo - gamma(64) <= exact && exact <= x.hi + gamma(64);
            assert!(encloses(frame.tangent.x, tan));
            assert!(encloses(frame.tangent.y, 0.0));
            assert!(encloses(frame.tangent.z, 1.0));
            assert!(encloses(frame.normal.x, cos));
            assert!(encloses(frame.normal.y, 0.0));
            assert!(encloses(frame.normal.z, -sin));
        }
    }

    /// A non-finite target is refused after the edge is read.
    #[test]
    fn a_bad_target_is_refused_after_a_good_read() {
        let k = Kernel::default();
        let flat = certify_flat(&k, &right_cone(), unit()).unwrap();
        let read = read_edge(&k, &flat, 0.0, &line([0.1, 0.2], [0.9, 0.8]), [0.0, 1.0]).unwrap();
        let err = read.develop(&k, &start(), f64::NAN).unwrap_err();
        assert!(matches!(
            err.develop_failure(),
            Some(DevelopFailure::NotFinite)
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
