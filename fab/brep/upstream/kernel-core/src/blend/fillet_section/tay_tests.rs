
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

    /// The sum shared over threads from the kept node factors ([`gn_area_sum_shared`]) is
    /// the serial sum, bit for bit: as series over points and intervals of w (a cell's sum,
    /// an interval's off the grid), for orders whose nodes are kept and one whose are not;
    /// and each node's term from its factors is the integrand's term.
    #[test]
    fn shared_area_sum_is_the_serial_sum_bit_for_bit() {
        let bits = |v: Ivl| (v.lo.to_bits(), v.hi.to_bits());
        for n in [2, 3, 4, KEPT_ORDERS] {
            for (lo, hi) in [(-0.3, -0.3), (-0.31, -0.29), (-1.0, 0.5), (0.6, 0.7)] {
                let series = Tay::of_terms(Ivl::new(lo, hi), Ivl::from(1.0));
                let serial = gn_area_sum(n, series);
                let shared = gn_area_sum_shared(n, series);
                for (a, b) in serial.c.iter().zip(&shared.c) {
                    assert_eq!(bits(*a), bits(*b), "{n} [{lo}, {hi}]");
                }
            }
        }
        let w = Tay::of_terms(Ivl::new(-0.31, -0.29), Ivl::from(1.0));
        for i in [0, 1, 2, AREA_N / 2 + 1, AREA_N - 1, AREA_N] {
            let a = area_term(3, i, w);
            let b = area_term_at(3, &AreaNode::new(3, i), w);
            for (x, y) in a.c.iter().zip(&b.c) {
                assert_eq!(bits(*x), bits(*y), "node {i}");
            }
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
        assert!(cells.kept().0 >= 1);
        // off the grid: taken on its own
        let off = cells.over(&k, Ivl::new(0.6, 0.7));
        assert!(off.c[0].lo <= gn_area_sum(2, 0.65) && gn_area_sum(2, 0.65) <= off.c[0].hi);
    }

    /// Copies of the cells share what any of them computed (the section build's spans
    /// certified beside each other): a sum one copy computed is the other's, bit for bit,
    /// and not computed again. Cells set up apart on the same grid take in each other's
    /// ([`GnAreaCells::absorb`]); another grid's are left out; `init` starts a store of its
    /// own, and the copies taken before keep theirs.
    #[test]
    fn copies_of_the_cells_share_what_either_computed() {
        let k = Kernel::default();
        let bits = |t: &Tay<Ivl>| t.c.map(|c| (c.lo.to_bits(), c.hi.to_bits()));
        let mut a = GnAreaCells::default();
        a.init(3, -1.0, 0.5, 8);
        let mut b = a.clone();
        let off = a.over(&k, Ivl::new(0.6, 0.7));
        let at = b.at(&k, -0.4);
        let cell = b.over(&k, Ivl::new(0.15, 0.3));
        assert_eq!(k.blend_counts.get().area_sums, 2);
        assert_eq!(bits(&b.over(&k, Ivl::new(0.6, 0.7))), bits(&off));
        assert_eq!(a.at(&k, -0.4).lo.to_bits(), at.lo.to_bits());
        assert_eq!(bits(&a.over(&k, Ivl::new(0.15, 0.3))), bits(&cell));
        assert_eq!(k.blend_counts.get().area_sums, 2);
        assert_eq!(a, b);
        assert_eq!(a.kept(), (1, 1, 1));
        // set up apart on the same grid: taken in, the same sums, not computed again
        let mut c = GnAreaCells::default();
        c.init(3, -1.0, 0.5, 8);
        let at_c = c.at(&k, -0.6);
        let off_c = c.over(&k, Ivl::new(0.75, 0.8));
        a.absorb(&c);
        let counted = k.blend_counts.get().area_sums;
        assert_eq!(a.at(&k, -0.6).hi.to_bits(), at_c.hi.to_bits());
        assert_eq!(bits(&b.over(&k, Ivl::new(0.75, 0.8))), bits(&off_c));
        assert_eq!(k.blend_counts.get().area_sums, counted);
        assert_eq!(b.kept(), (1, 2, 2));
        // another grid's are left out
        let mut other = GnAreaCells::default();
        other.init(3, -1.0, 0.25, 8);
        let _ = other.at(&k, -0.7);
        a.absorb(&other);
        assert_eq!(a.kept(), (1, 2, 2));
        // a store of its own after init; the copy keeps the one it shared
        a.init(3, -1.0, 0.5, 8);
        assert_eq!(a.kept(), (0, 0, 0));
        assert_eq!(b.kept(), (1, 2, 2));
        assert_ne!(a, b);
    }

    /// f9b133a (smlib#109): an interval off the grid and a point of w are each summed once,
    /// and a kept sum is the one a fresh sum gives, bit for bit; `Init` forgets them. Since
    /// #13383 an interval is kept by its ends widened to a grid matched to its width
    /// ([`snap_out`]): the fresh sum is the widened interval's.
    #[test]
    fn sums_off_the_cells_are_kept_by_their_bits() {
        let k = Kernel::default();
        let mut cells = GnAreaCells::default();
        cells.init(3, -1.0, 0.5, 8);
        let off = Ivl::new(0.6, 0.7);
        // width 0.1: a step of 2^-6, so [38, 45] steps
        let wide = snap_out(off);
        assert_eq!((wide.lo, wide.hi), (38.0 / 64.0, 45.0 / 64.0));
        let fresh_off = gn_area_sum(3, Tay::of_terms(wide, Ivl::from(1.0)));
        let fresh_at = gn_area_sum::<Ivl>(3, Ivl::from(-0.25));
        for _ in 0..3 {
            assert_eq!(cells.over(&k, off), fresh_off);
            assert_eq!(cells.at(&k, -0.25), fresh_at);
        }
        assert_eq!(k.blend_counts.get().area_sums, 2);
        // inside the grid: the cells', not counted
        let _ = cells.over(&k, Ivl::new(-0.3, -0.2));
        assert_eq!(k.blend_counts.get().area_sums, 2);
        // another point is another sum; the next ulp of the same interval's end widens to
        // the same interval and shares its sum, one past the grid's next step does not
        let _ = cells.at(&k, -0.24);
        let _ = cells.over(&k, Ivl::new(0.6, f64::from_bits(0.7_f64.to_bits() + 1)));
        assert_eq!(k.blend_counts.get().area_sums, 3);
        let _ = cells.over(&k, Ivl::new(0.6, 0.71));
        assert_eq!(k.blend_counts.get().area_sums, 4);
        cells.init(3, -1.0, 0.5, 8);
        assert_eq!((cells.kept().1, cells.kept().2), (0, 0));
        let _ = cells.at(&k, -0.25);
        assert_eq!(k.blend_counts.get().area_sums, 5);
    }

    /// #13383: the widened interval holds the interval, grows by at most half its width,
    /// and keeps a point or an interval with an infinite end as they are; nearby
    /// intervals of about the same width widen to the same one.
    #[test]
    fn snap_out_holds_the_interval_and_shares_nearby_ones() {
        let cases = [
            (0.6, 0.7),
            (-0.5252124045875581, -0.5252124045875555),
            (-1.0e-300, 1.0e-300),
            (1.0e10, 1.0e10 + 3.0),
            (-0.3, -0.2999999),
        ];
        for (lo, hi) in cases {
            let s = snap_out(Ivl::new(lo, hi));
            assert!(
                s.lo <= lo && s.hi >= hi,
                "[{lo}, {hi}] -> [{}, {}]",
                s.lo,
                s.hi
            );
            assert!(
                (s.hi - s.lo) <= 1.5 * (hi - lo),
                "[{lo}, {hi}] grew past half"
            );
        }
        for (lo, hi) in [(0.5, 0.5), (0.0, f64::INFINITY), (f64::NEG_INFINITY, 0.0)] {
            let s = snap_out(Ivl::new(lo, hi));
            assert_eq!(
                (s.lo.to_bits(), s.hi.to_bits()),
                (lo.to_bits(), hi.to_bits())
            );
        }
        // a few ulps apart, the same width's grid: one interval
        let a = snap_out(Ivl::new(0.25 + 1.0e-9, 0.25 + 9.0e-9));
        let b = snap_out(Ivl::new(0.25 + 1.0e-9 + 2.0e-16, 0.25 + 9.0e-9 - 3.0e-16));
        assert_eq!(
            (a.lo.to_bits(), a.hi.to_bits()),
            (b.lo.to_bits(), b.hi.to_bits())
        );
    }

    /// #13383: the cases [`snap_out`]'s proof turns on. Kept as they are: a NaN end, a
    /// width that overflows (`d = inf`), a subnormal width. On its grid already: the same
    /// interval. The worst growth: a width just over four steps whose low end is just under
    /// a grid line and high end just over one, six steps wide after (`1.5 d` less a hair).
    /// Nested: an interval inside another widens inside the other's widened interval.
    #[test]
    fn snap_out_keeps_what_it_cannot_widen_and_nests() {
        let same = |lo: f64, hi: f64| {
            let s = snap_out(Ivl::new(lo, hi));
            assert_eq!(
                (s.lo.to_bits(), s.hi.to_bits()),
                (lo.to_bits(), hi.to_bits()),
                "[{lo}, {hi}] -> [{}, {}]",
                s.lo,
                s.hi
            );
        };
        same(f64::NAN, 0.5);
        same(0.5, f64::NAN);
        same(-1.0e308, 1.0e308);
        same(0.0, 4.0 * f64::from_bits(1));
        same(0.5, 0.75);
        // step 2^-5: lo 2^-5 - 2^-20 floors to 0, hi 5 * 2^-5 + 2^-20 ceils to 6 * 2^-5
        let nudge = 9.5367431640625e-7; // 2^-20
        let lo = 0.03125 - nudge;
        let hi = 0.15625 + nudge;
        let s = snap_out(Ivl::new(lo, hi));
        assert_eq!((s.lo, s.hi), (0.0, 0.1875));
        let grown = (s.hi - s.lo) / (hi - lo);
        assert!(grown > 1.4999 && grown < 1.5, "{grown}");
        let nested = [
            ((0.6, 0.7), (0.61, 0.69)),
            ((0.6, 0.7), (0.6, 0.6000001)),
            ((-0.53, -0.52), (-0.5252124045875581, -0.5252124045875555)),
            (
                (0.25 + 1.0e-9, 0.25 + 9.0e-9),
                (0.25 + 2.0e-9, 0.25 + 3.0e-9),
            ),
        ];
        for ((olo, ohi), (ilo, ihi)) in nested {
            let (o, i) = (snap_out(Ivl::new(olo, ohi)), snap_out(Ivl::new(ilo, ihi)));
            assert!(
                o.lo <= i.lo && i.hi <= o.hi,
                "[{ilo}, {ihi}] -> [{}, {}] not in [{}, {}]",
                i.lo,
                i.hi,
                o.lo,
                o.hi
            );
        }
    }

    /// #13383: off the cells' grid, an interval whose widened interval would reach w = 1
    /// (where I's integrand divides by 0) is summed as it is: `[0.82, 0.98]`, width 0.16,
    /// step 2^-5, would widen to `[0.8125, 1]`. The series is finite, and the interval it
    /// holds is the one asked. One whose widened interval stays under 1 is widened.
    #[test]
    fn sums_off_the_cells_stay_below_one() {
        let k = Kernel::default();
        let mut cells = GnAreaCells::default();
        cells.init(2, -0.6, -0.5, 8);
        let w = Ivl::new(0.82, 0.98);
        assert_eq!(snap_out(w).hi, 1.0);
        let (series, held) = cells.over_held(&k, w);
        assert_eq!((held.lo, held.hi), (0.82, 0.98));
        assert!(
            series
                .c
                .iter()
                .all(|c| c.lo.is_finite() && c.hi.is_finite()),
            "{series:?}"
        );
        let (_, held) = cells.over_held(&k, Ivl::new(0.6, 0.7));
        assert_eq!((held.lo, held.hi), (38.0 / 64.0, 45.0 / 64.0));
        // on the grid: the interval asked
        let on = Ivl::new(-0.58, -0.52);
        let (_, held) = cells.over_held(&k, on);
        assert_eq!((held.lo, held.hi), (on.lo, on.hi));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
