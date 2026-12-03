
    use super::*;
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{
        BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
    };

    /// A quarter of the tube about the x axis from `x = 0` to `x = 1`, over `u` in [0, 1]
    /// along x and `v` in [0, 1] from `(x, 0, rho)` to `(x, rho, 0)`, whose distance from the
    /// axis is `rho(u) = r0 + bump u (u - 1/2) (u - 1)`, in exact rational form: on balls of
    /// radius `r0` along the axis at `u = 0`, `1/2` and `1`, off them in between, most
    /// (`bump / (12 sqrt 3)`) at `u = 1/2 -+ 1/(2 sqrt 3)`.
    pub(in crate::blend) fn bulged_tube(r0: f64, bump: f64) -> Surface {
        // u (u - 1/2) (u - 1) in cubic Bernstein form: 0, 1/6, -1/6, 0
        let rho = [r0, r0 + bump / 6.0, r0 - bump / 6.0, r0];
        let xs = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        let mut points = Vec::new();
        let mut weights = Vec::new();
        for (x, r) in xs.into_iter().zip(rho) {
            for (p, w) in [
                (Point3::new(x, 0.0, r), 1.0),
                (Point3::new(x, r, r), core::f64::consts::FRAC_1_SQRT_2),
                (Point3::new(x, r, 0.0), 1.0),
            ] {
                points.push(p);
                weights.push(w);
            }
        }
        Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 3,
                v_degree: 2,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[4, 4],
                v_multiplicities: &[3, 3],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                uv_domain: None,
            })
            .unwrap(),
        )
    }

    fn ball(x: f64, r: f64) -> Ball {
        Ball {
            c: Point3::new(x, 0.0, 0.0),
            r,
            at: x,
        }
    }

    /// The family through balls of radius `r(x)` at `xs`, about the span `[0, 1]`.
    fn family(xs: &[f64], r: impl Fn(f64) -> f64) -> BallFamily {
        let nodes: Vec<Ball> = xs.iter().map(|&x| ball(x, r(x))).collect();
        BallFamily::through(&nodes, 0.5, [0.0, 1.0]).unwrap()
    }

    fn bound_of(skin: &Surface, family: &BallFamily, tol: f64) -> f64 {
        let k = &Kernel::default();
        span_bound(
            k,
            skin,
            family,
            [0.0, 1.0],
            [0.0, 1.0],
            tol,
            &Binomials::new(),
        )
        .unwrap()
    }

    /// A tube of radius `r0 + delta` about balls of radius `r0` is `delta` outside their
    /// envelope everywhere (closed form); one of `r0 - delta`, `delta` inside. The bound
    /// holds and is tight.
    #[test]
    fn the_bound_of_a_tube_off_its_balls_is_its_offset() {
        let r0 = 2.0;
        let family = family(&[0.0, 0.5, 1.0], |_| r0);
        for delta in [3e-5, -3e-5, 1e-3, -1e-3] {
            let skin = bulged_tube(r0 + delta, 0.0);
            let b = bound_of(&skin, &family, 4e-5);
            assert!(b >= delta.abs(), "{delta}: {b}");
            assert!(b <= delta.abs() * (1.0 + 1e-6) + 1e-12, "{delta}: {b}");
        }
        // on its balls: only rounding
        let b = bound_of(&bulged_tube(r0, 0.0), &family, 4e-5);
        assert!(b < 1e-12, "{b}");
    }

    /// A tube bulged between the three balls it passes through: the bound holds over the
    /// whole span against the closed form `|rho(u) - r0|` (largest `bump / (12 sqrt 3)`),
    /// and is tight enough to tell a bulge under the tolerance from one over it.
    #[test]
    fn the_bound_of_a_bulge_between_the_balls_covers_its_peak() {
        let r0 = 2.0;
        let family = family(&[-0.25, 0.0, 0.5, 1.0, 1.25], |_| r0);
        let peak = |bump: f64| bump.abs() / (12.0 * 3.0_f64.sqrt());
        for bump in [1e-4, -1e-4, 2e-3, 0.1] {
            let b = bound_of(&bulged_tube(r0, bump), &family, 4e-5);
            assert!(b >= peak(bump), "{bump}: {b} < {}", peak(bump));
            // (pieces are quartered only while over the tolerance)
            assert!(
                b <= (1.5 * peak(bump)).max(4e-5),
                "{bump}: {b} vs {}",
                peak(bump)
            );
        }
    }

    /// Balls whose radius outruns their centres (`|r'| >= |c'|`) have no envelope: the
    /// family's second derivative is not positive, and nothing is proved.
    #[test]
    fn nesting_balls_prove_nothing() {
        let family = family(&[0.0, 0.5, 1.0], |x| 1.0 + 2.0 * x);
        assert_eq!(
            bound_of(&bulged_tube(2.0, 0.0), &family, 4e-5),
            f64::INFINITY
        );
    }

    /// A side that is NaN proves nothing: the piece's bound is infinite, not the other
    /// side's alone (`f64::max` drops a NaN).
    #[test]
    fn a_side_that_is_nan_leaves_the_piece_unproved() {
        assert_eq!(combine(-1e-6, f64::NAN), f64::INFINITY);
        assert_eq!(combine(f64::NAN, 1e-6), f64::INFINITY);
        assert_eq!(combine(f64::NEG_INFINITY, 0.0), f64::INFINITY);
        let b = combine(-1e-6, 2e-6);
        assert!((2e-6..=2e-6 * (1.0 + 1e-12)).contains(&b), "{b}");
    }

    /// A coefficient that is not finite proves nothing: no range (`min`/`max` would drop a
    /// NaN quotient and range the others alone).
    #[test]
    fn a_quotient_with_a_coefficient_that_is_not_finite_has_no_range() {
        let bi = &Binomials::new();
        let poly = |c: Vec<f64>| Poly {
            p: Bernstein2::new(1, 0, c).unwrap(),
            e: 0.0,
        };
        let ones = poly(vec![1.0, 1.0]);
        assert!(quotient_range(&poly(vec![1.0, 2.0]), &ones, bi)
            .unwrap()
            .is_some());
        for bad in [f64::NAN, f64::INFINITY] {
            assert!(quotient_range(&poly(vec![1.0, bad]), &ones, bi)
                .unwrap()
                .is_none());
        }
    }

    #[test]
    fn a_family_needs_three_finite_balls_in_increasing_parameter_over_its_span() {
        let through = |nodes: &[Ball]| BallFamily::through(nodes, 0.5, [0.0, 1.0]);
        assert!(through(&[ball(0.0, 1.0), ball(0.5, 1.0), ball(1.0, 1.0)]).is_some());
        assert!(through(&[ball(0.0, 1.0), ball(1.0, 1.0), ball(0.5, 1.0)]).is_none());
        assert!(through(&[ball(0.0, 1.0), ball(0.5, f64::NAN), ball(1.0, 1.0)]).is_none());
        assert!(through(&[ball(0.0, 1.0), ball(0.5, 1.0)]).is_none());
        assert!(through(&[ball(0.0, 1.0), ball(0.5, 1.0), ball(0.9, 1.0)]).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
