
    use super::*;
    use crate::math::det;
    use crate::nurbs::knots::Side;
    use std::f64::consts::FRAC_1_SQRT_2;

    /// The quarter circle of radius `r` about `(cx, cy, z)` from angle `a0` (a rational
    /// quadratic Bézier, weights 1, √½, 1).
    fn quarter(r: f64, cx: f64, cy: f64, z: f64, a0: f64) -> Curve {
        let (c, s) = (det::cos(a0), det::sin(a0));
        let at = |x: f64, y: f64| (cx + r * (c * x - s * y), cy + r * (s * x + c * y));
        let (p0, p1, p2) = (at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0));
        let w = FRAC_1_SQRT_2;
        let pw = vec![
            CPoint::new(p0.0, p0.1, z, 1.0),
            CPoint::new(p1.0 * w, p1.1 * w, z * w, w),
            CPoint::new(p2.0, p2.1, z, 1.0),
        ];
        Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
    }

    fn circle(r: f64, cx: f64, cy: f64, z: f64) -> RefCircle {
        RefCircle {
            center: Vec3::new(cx, cy, z),
            x_axis: Vec3::new(1.0, 0.0, 0.0),
            y_axis: Vec3::new(0.0, 1.0, 0.0),
            radius: r,
        }
    }

    /// A non-rational cubic B-spline through `n + 1` points of the quarter circle of radius
    /// `r` about the origin, raised by `dz` (interpolating each span's ends and tangents:
    /// the Hermite form of each span, which keeps it within `r (1 - cos(h/2))`-scale of the
    /// circle).
    fn cubic_along(r: f64, n: u32, dz: f64) -> Curve {
        let h = std::f64::consts::FRAC_PI_2 / f64::from(n);
        let k = 4.0 / 3.0 * det::tan(h / 4.0);
        let mut pw = Vec::new();
        let mut knots = vec![0.0; 4];
        for i in 0..n {
            let (a, b) = (h * f64::from(i), h * f64::from(i + 1));
            let p = |t: f64| (r * det::cos(t), r * det::sin(t));
            let d = |t: f64| (-r * det::sin(t), r * det::cos(t));
            let (pa, pb, da, db) = (p(a), p(b), d(a), d(b));
            if i == 0 {
                pw.push(CPoint::new(pa.0, pa.1, dz, NOW));
            }
            pw.push(CPoint::new(pa.0 + k * da.0, pa.1 + k * da.1, dz, NOW));
            pw.push(CPoint::new(pb.0 - k * db.0, pb.1 - k * db.1, dz, NOW));
            pw.push(CPoint::new(pb.0, pb.1, dz, NOW));
            if i + 1 < n {
                knots.extend([b / h, b / h, b / h]);
            }
        }
        knots.extend([f64::from(n); 4]);
        Curve::new(pw, 3, knots).unwrap()
    }

    /// The refinement's rounding allowance of two quarters about `(4, 248, 7)` of radius
    /// 1.15 (module docs): per curve `2 e (1 + P) / W̃` with `e = 2 γ_12` of the largest
    /// homogeneous coordinate (below 250), `P` below 250 and `W̃ = √½`; then 1% and 1e-11
    /// for the remaining few-`γ` steps on numbers near 1.
    fn allowance() -> f64 {
        let e = 2.0 * gamma(12) * 250.0;
        2.0 * (2.0 * e * 251.0 / FRAC_1_SQRT_2) * 1.01 + 1e-11
    }

    #[test]
    fn an_arc_is_no_distance_from_itself() {
        let a = quarter(1.15, 4.0, 248.0, 7.0, 0.5);
        let c = circle(1.15, 4.0, 248.0, 7.0);
        let d = hausdorff_about_circle(&a, [0.0, 1.0], &a, [0.0, 1.0], &c)
            .unwrap()
            .unwrap();
        assert!(d <= allowance(), "{d} vs {}", allowance());
    }

    /// Two quarter arcs of radii `r` and `r + δ` about one center, the second also raised
    /// by `ε`: every point of each is `√(δ² + ε²)` from the other (closed form), and the bound
    /// is no less and only rounding more.
    #[test]
    fn concentric_arcs_are_bounded_by_their_closed_form_distance() {
        for (dr, dz) in [(1e-5, 0.0), (0.0, 1e-5), (3e-6, 4e-6), (1e-3, 0.0)] {
            let a = quarter(1.15, 4.0, 248.0, 7.0, 0.0);
            let b = quarter(1.15 + dr, 4.0, 248.0, 7.0 + dz, 0.0);
            let want = (dr * dr + dz * dz).sqrt();
            let c = circle(1.15, 4.0, 248.0, 7.0);
            let d = hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, 1.0], &c)
                .unwrap()
                .unwrap();
            let allow = allowance();
            assert!(
                d >= want && d <= want * (1.0 + 1e-9) + allow,
                "{d} vs {want}"
            );
            let d = hausdorff_about_circle(&b, [0.0, 1.0], &a, [0.0, 1.0], &c)
                .unwrap()
                .unwrap();
            assert!(
                d >= want && d <= want * (1.0 + 1e-9) + allow,
                "{d} vs {want}"
            );
        }
    }

    /// One arc and the same arc rotated by `θ` about its center: the Hausdorff distance is the
    /// chord `2 r sin(θ / 2)` between their ends (closed form); either orientation.
    #[test]
    fn arcs_of_one_circle_differing_in_extent_are_bounded_by_their_end_chord() {
        let r = 1.15;
        let c = circle(r, 0.0, 0.0, 0.0);
        for theta in [1e-5, 1e-3, 0.1] {
            let a = quarter(r, 0.0, 0.0, 0.0, 0.0);
            let b = quarter(r, 0.0, 0.0, 0.0, theta);
            let want = 2.0 * r * det::sin(theta / 2.0);
            let d = hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, 1.0], &c)
                .unwrap()
                .unwrap();
            assert!(
                d >= want && d <= want * (1.0 + 1e-6) + 1e-11,
                "{d} vs {want}"
            );
            let rev = b.reversed().unwrap();
            let d = hausdorff_about_circle(&a, [0.0, 1.0], &rev, [0.0, 1.0], &c)
                .unwrap()
                .unwrap();
            assert!(
                d >= want && d <= want * (1.0 + 1e-6) + 1e-11,
                "{d} vs {want}"
            );
        }
    }

    /// An arc against a polynomial cubic along it, of another parameterisation: the bound
    /// holds the curve's sampled distance from the circle (a lower bound of the Hausdorff
    /// distance), and is within twice the cubic's sampled radial error plus its rise.
    #[test]
    fn an_arc_and_a_cubic_along_it_are_bounded() {
        let r = 1.15;
        let c = circle(r, 0.0, 0.0, 0.0);
        let a = quarter(r, 0.0, 0.0, 0.0, 0.0);
        for (n, dz) in [(1, 0.0), (4, 0.0), (8, 2e-6)] {
            let b = cubic_along(r, n, dz);
            let hi = f64::from(n);
            let mut sampled = 0.0_f64;
            for i in 0..=4000 {
                let p = b.eval(hi * f64::from(i) / 4000.0, Side::Left).unwrap();
                let rho = (p.x * p.x + p.y * p.y).sqrt();
                sampled = sampled.max((det::powi(rho - r, 2) + p.z * p.z).sqrt());
            }
            let d = hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, hi], &c)
                .unwrap()
                .unwrap();
            assert!(d >= sampled, "{d} < {sampled}");
            assert!(d <= 2.0 * sampled + 1e-10, "{d} vs {sampled}");
        }
    }

    #[test]
    fn a_half_turn_or_a_curve_off_the_circle_has_no_bound() {
        let r = 1.0;
        let c = circle(r, 0.0, 0.0, 0.0);
        let a = quarter(r, 0.0, 0.0, 0.0, 0.0);
        // the opposite quarter: its ends are not on the first's side
        let b = quarter(r, 0.0, 0.0, 0.0, std::f64::consts::PI);
        assert!(hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, 1.0], &c)
            .unwrap()
            .is_none());
        // a sub-interval of no length, and one outside the domain
        assert!(hausdorff_about_circle(&a, [0.5, 0.5], &a, [0.0, 1.0], &c).is_err());
        assert!(hausdorff_about_circle(&a, [0.0, 1.5], &a, [0.0, 1.0], &c).is_err());
    }

    /// A degree-1 curve whose interior knot is repeated past its degree breaks there: its two
    /// segments do not join, so pieces bounded one by one bound no connected curve; refused.
    #[test]
    fn an_interior_knot_past_the_degree_is_refused() {
        let c = circle(1.0, 0.0, 0.0, 0.0);
        let a = quarter(1.0, 0.0, 0.0, 0.0, 0.0);
        let pw = vec![
            CPoint::new(1.0, 0.0, 0.0, NOW),
            CPoint::new(0.9, 0.1, 0.0, NOW),
            CPoint::new(0.1, 0.9, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
        ];
        let b = Curve::new(pw, 1, vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0]).unwrap();
        let got = hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, 1.0], &c);
        assert!(
            matches!(got, Err(SolidError::InvalidInput { .. })),
            "{got:?}"
        );
    }

    /// A circle of a radius below [`R_MIN`] has no bound (an answer, not a failure), even
    /// for an arc against itself.
    #[test]
    fn a_radius_below_the_range_has_no_bound() {
        let r = R_MIN / 10.0;
        let c = circle(r, 0.0, 0.0, 0.0);
        let a = quarter(r, 0.0, 0.0, 0.0, 0.0);
        let got = hausdorff_about_circle(&a, [0.0, 1.0], &a, [0.0, 1.0], &c).unwrap();
        assert_eq!(got, None);
    }

    /// The arc raised by `10^-200` against the arc in the circle's plane: their Hausdorff
    /// distance is `10^-200` (closed form), whose square underflows. The bound is still
    /// given, at least that distance and at most the rounding scale of a unit arc.
    #[test]
    fn an_offset_whose_square_underflows_is_still_bounded() {
        let c = circle(1.0, 0.0, 0.0, 0.0);
        let a = quarter(1.0, 0.0, 0.0, 1e-200, 0.0);
        let b = quarter(1.0, 0.0, 0.0, 0.0, 0.0);
        let d = hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, 1.0], &c)
            .unwrap()
            .unwrap();
        assert!((1e-200..1e-11).contains(&d), "{d}");
    }

    /// Two quadratic Béziers with every weight `w`: ends `(1, ∓1/4)` and middle control points
    /// `(1, 0)` and `(33/32, 0)`, so `b`'s midpoint `(1 + 1/64, 0)` is `1/64` from `a` (the
    /// segment `x = 1`; closed form), and the bound is at least that. Scaling every weight
    /// by one factor leaves the curves, and the bound, as they are: at `w = 2^-536` the
    /// products of weights would round in the subnormal range unscaled.
    #[test]
    fn a_bound_does_not_depend_on_the_weights_scale() {
        let c = circle(1.0, 0.0, 0.0, 0.0);
        let bez = |mid: f64, w: f64| {
            let pw = [(1.0, -0.25), (mid, 0.0), (1.0, 0.25)]
                .iter()
                .map(|&(x, y)| CPoint::new(x * w, y * w, 0.0, w))
                .collect();
            Curve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap()
        };
        let tiny = det::powi(2.0_f64, -536);
        let mut got = Vec::new();
        for w in [1.0, tiny, 4.0] {
            let (a, b) = (bez(1.0, w), bez(33.0 / 32.0, w));
            let d = hausdorff_about_circle(&a, [0.0, 1.0], &b, [0.0, 1.0], &c)
                .unwrap()
                .unwrap();
            assert!(d >= 1.0 / 64.0, "w = {w}: {d}");
            got.push(d);
        }
        assert!(got.windows(2).all(|p| p[0] == p[1]), "{got:?}");
    }

    /// Sub-intervals: the arc over `[0, 1/2]` against itself over `[0, 1/2]` and over
    /// `[0, 1]`; the second differs by the second half's extent, the chord from the midpoint
    /// to the end (closed form `2 r sin(π/8)`, the quarter's half being an eighth turn).
    #[test]
    fn sub_intervals_are_bounded() {
        let r = 1.15;
        let c = circle(r, 0.0, 0.0, 0.0);
        let a = quarter(r, 0.0, 0.0, 0.0, 0.0);
        let d = hausdorff_about_circle(&a, [0.0, 0.5], &a, [0.0, 0.5], &c)
            .unwrap()
            .unwrap();
        assert!(d < 1e-11, "{d}");
        let want = 2.0 * r * det::sin(std::f64::consts::PI / 8.0);
        let d = hausdorff_about_circle(&a, [0.0, 0.5], &a, [0.0, 1.0], &c)
            .unwrap()
            .unwrap();
        assert!(d >= want && d <= want * (1.0 + 1e-9), "{d} vs {want}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
