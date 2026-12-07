
    use super::*;

    /// `T_m(x)` for `x >= 1` by its closed form, independent of the recurrence.
    fn cheb(m: usize, x: f64) -> f64 {
        det::cosh(m as f64 * det::acosh(x))
    }

    /// The circle section's weight `1 - 2 t (1 - t) (1 - c)` is at most 1 over the
    /// certificate's `[0, 1]` (the `max W` of the growth: the distance is proved there) and
    /// exceeds 1 off it; the growth is the closed form of
    /// definitions-and-certificates 6.4 with that `W`, the chord's being 1.
    #[test]
    fn the_growth_past_the_section_is_the_closed_form() {
        let ext = [-0.697_676_318_880_472_2, 0.0];
        let (reach, v) = (2.0 * 0.697_676_318_880_472_2 + 1.0, [1.5, 0.75]);
        let ld = 3;
        let m = 2 * (ld - 1);
        let want = cheb(m, reach) * (1.0 * v[0]) / (1.0 * v[1]) * (1.0 + gamma(4 * m + 16));
        let got = section_growth(1, ld, reach, ext, v, None).unwrap();
        assert!(
            (got - want).abs() <= 1e-12 * want,
            "circle growth {got}, wanted {want}"
        );
        let chord = section_growth(0, 2, reach, ext, v, None).unwrap();
        let want = cheb(2, reach) * v[0] / v[1] * (1.0 + gamma(4 * 2 + 16));
        assert!((chord - want).abs() <= 1e-12 * want, "chord growth {chord}");
    }

    /// The circle's weight over a certified range outside `[0, 1]` (an extension of an
    /// extension) reaches `1 + 2 max(0, t (t - 1))`, the chord's stays 1.
    #[test]
    fn the_circles_weight_past_its_arc_is_above_one() {
        let t = 0.697_676_318_880_472_2;
        let (hi, lo) =
            section_weight_range(1, [-t, 0.0], [-2.0 * t, -t], || Ok([0.0, 0.0])).unwrap();
        assert!(
            (hi - (1.0 + 2.0 * t * (1.0 + t))).abs() <= 1e-15 * hi,
            "hi {hi}"
        );
        assert_eq!(lo, 1.0);
        let chord = section_weight_range(0, [-t, 0.0], [-2.0 * t, -t], || Ok([0.0, 0.0]));
        assert_eq!(chord.unwrap(), (1.0, 1.0));
    }

    /// A rational curve of degree 7 (weights positive), as homogeneous control points.
    fn curve() -> Vec<Hpt> {
        (0..8)
            .map(|i| {
                let x = f64::from(i);
                (
                    Vec3::new(x, det::sin(0.7 * x) * 3.0, det::cos(0.3 * x * x)),
                    1.0 + 0.3 * det::sin(1.3 * x),
                )
            })
            .collect()
    }

    /// The homogeneous value at `tau` by the Bernstein form (binomials and powers, no
    /// de Casteljau: independent of the code under test).
    fn at(pts: &[Hpt], tau: f64) -> (Vec3, f64) {
        let d = pts.len() - 1;
        let mut binom = 1.0_f64;
        let (mut p, mut w) = (Vec3::ZERO, 0.0);
        for (i, &(q, wq)) in pts.iter().enumerate() {
            let b = binom * det::powi(tau, i as i32) * det::powi(1.0 - tau, (d - i) as i32);
            p += q * b;
            w += wq * b;
            binom = binom * (d - i) as f64 / (i + 1) as f64;
        }
        (p, w)
    }

    fn off(a: (Vec3, f64), b: (Vec3, f64)) -> f64 {
        let d = a.0 - b.0;
        d.x.abs()
            .max(d.y.abs())
            .max(d.z.abs())
            .max((a.1 - b.1).abs())
    }

    #[test]
    fn extrapolating_over_0_1_returns_the_curve_and_agrees_with_sub_curve_inside() {
        let c = curve();
        let (same, _) = extrapolate_curve(&c, 0.0, 1.0).unwrap();
        assert_eq!(same, c);
        let (cut, _) = extrapolate_curve(&c, 0.2, 0.7).unwrap();
        let want = sub_curve(&c, 0.2, 0.7);
        for (x, y) in cut.iter().zip(&want) {
            assert!(off(*x, *y) < 1e-13, "{x:?} against {y:?}");
        }
    }

    #[test]
    fn extrapolating_past_0_1_is_the_same_curve_within_its_rounding() {
        let c = curve();
        for (lo, hi) in [(-0.7, 0.0), (-1.4, 0.1), (0.9, 1.6), (-0.3, 1.2)] {
            let (cut, e) = extrapolate_curve(&c, lo, hi).unwrap();
            let mut worst = 0.0_f64;
            for j in 0..=10 {
                let u = f64::from(j) / 10.0;
                worst = worst.max(off(at(&cut, u), at(&c, lo + u * (hi - lo))));
            }
            assert!(worst > 0.0 || e > 0.0);
            assert!(
                worst <= e,
                "[{lo}, {hi}]: observed {worst} over its bound {e}"
            );
            assert!(worst < 1e-9, "[{lo}, {hi}]: {worst} is not the same curve");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
