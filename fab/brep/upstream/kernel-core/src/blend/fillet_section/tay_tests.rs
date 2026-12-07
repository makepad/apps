
    use super::*;

    #[test]
    fn series_ring_and_functions() {
        // (1 + x)^2 / (1 + x) = 1 + x
        let a = Tay::of_terms(1.0, 1.0);
        let q = (a * a) / a;
        assert!((q.c[0] - 1.0).abs() < 1e-15 && (q.c[1] - 1.0).abs() < 1e-15);
        assert!(q.c[2..].iter().all(|c| c.abs() < 1e-15));
        // sqrt(1 + x): 1, 1/2, -1/8, 1/16, -5/128
        let r = tay_sqrt(&a);
        for (c, e) in r.c.iter().zip([1.0, 0.5, -0.125, 0.0625, -5.0 / 128.0]) {
            assert!((c - e).abs() < 1e-15, "{c} {e}");
        }
        // sin x, cos x at 0
        let (s, c) = tay_sin_cos(&Tay::of_terms(0.0, 1.0));
        for (x, e) in s.c.iter().zip([0.0, 1.0, 0.0, -1.0 / 6.0, 0.0]) {
            assert!((x - e).abs() < 1e-15);
        }
        for (x, e) in c.c.iter().zip([1.0, 0.0, -0.5, 0.0, 1.0 / 24.0]) {
            assert!((x - e).abs() < 1e-15);
        }
    }

    /// The right angle's target, u = pi/4: (sin u - u cos u) / sin^3 u, against the old
    /// cot form (cot(a/2) - (pi - a)/2) / (cot(a/2) cos^2(a/2)) at a = pi/2.
    #[test]
    fn target_is_the_cot_form() {
        for a in [0.3_f64, 1.0, core::f64::consts::FRAC_PI_2, 2.5] {
            let u = 0.5 * (core::f64::consts::PI - a);
            let t = gn_target(&Tay::<f64>::lift(u)).c[0];
            let h = 0.5 * a;
            let cot = det::cos(h) / det::sin(h);
            let e = (cot - 0.5 * (core::f64::consts::PI - a)) / (cot * det::cos(h) * det::cos(h));
            assert!((t - e).abs() < 1e-13 * e.abs(), "{a} {t} {e}");
        }
    }

    /// The closed-form integrand sums to the integral of `a b' - a' b`: w = 0 is the
    /// section with no thumbweight; the derivative series agrees with a difference.
    #[test]
    fn area_sum_and_its_derivative() {
        for n in 2..=4 {
            let i0 = gn_area_sum(n, -0.3_f64);
            let s = gn_area_sum(n, Tay::of_terms(-0.3_f64, 1.0));
            assert!((s.c[0] - i0).abs() < 1e-15);
            let h = 1e-6;
            let fd = (gn_area_sum(n, -0.3 + h) - gn_area_sum(n, -0.3 - h)) / (2.0 * h);
            assert!((s.c[1] - fd).abs() < 1e-7, "{n} {} {fd}", s.c[1]);
            assert!(s.c[1] < 0.0);
            // the interval sum holds the double one
            let iv = gn_area_sum(n, Ivl::from(-0.3));
            assert!(iv.lo <= i0 && i0 <= iv.hi && iv.hi - iv.lo < 1e-9);
        }
    }

    #[test]
    fn cells_hold_the_series_over_their_cells() {
        let k = Kernel::default();
        let mut cells = GnAreaCells::default();
        cells.init(2, -1.0, 0.5, 8);
        let w = Ivl::new(-0.3, -0.2);
        let r = cells.over(&k, w);
        let at = gn_area_sum(2, Tay::of_terms(-0.25_f64, 1.0));
        for (ri, ai) in r.c.iter().zip(&at.c) {
            assert!(ri.lo <= *ai && *ai <= ri.hi);
        }
        assert!(cells.series.iter().filter(|s| s.is_some()).count() >= 1);
        // off the grid: taken on its own
        let off = cells.over(&k, Ivl::new(0.6, 0.7));
        assert!(off.c[0].lo <= gn_area_sum(2, 0.65) && gn_area_sum(2, 0.65) <= off.c[0].hi);
    }

    /// f9b133a (smlib#109): an interval off the grid and a point of w are each summed once,
    /// and a kept sum is the one a fresh sum gives, bit for bit; `Init` forgets them.
    #[test]
    fn sums_off_the_cells_are_kept_by_their_bits() {
        let k = Kernel::default();
        let mut cells = GnAreaCells::default();
        cells.init(3, -1.0, 0.5, 8);
        let off = Ivl::new(0.6, 0.7);
        let fresh_off = gn_area_sum(3, Tay::of_terms(off, Ivl::from(1.0)));
        let fresh_at = gn_area_sum::<Ivl>(3, Ivl::from(-0.25));
        for _ in 0..3 {
            assert_eq!(cells.over(&k, off), fresh_off);
            assert_eq!(cells.at(&k, -0.25), fresh_at);
        }
        assert_eq!(k.blend_counts.get().area_sums, 2);
        // inside the grid: the cells', not counted
        let _ = cells.over(&k, Ivl::new(-0.3, -0.2));
        assert_eq!(k.blend_counts.get().area_sums, 2);
        // another point, and the next ulp of the same interval's end, are other sums
        let _ = cells.at(&k, -0.24);
        let _ = cells.over(&k, Ivl::new(0.6, f64::from_bits(0.7_f64.to_bits() + 1)));
        assert_eq!(k.blend_counts.get().area_sums, 4);
        cells.init(3, -1.0, 0.5, 8);
        assert!(cells.off.is_empty() && cells.at.is_empty());
        let _ = cells.at(&k, -0.25);
        assert_eq!(k.blend_counts.get().area_sums, 5);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
