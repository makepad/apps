
    use super::*;

    #[test]
    fn rounding_bounds_keep_the_previous_bits() {
        assert_eq!(UNIT.to_bits(), (f64::EPSILON / 2.0).to_bits());
        let powers = (0..usize::BITS).flat_map(|bit| {
            let n = 1usize << bit;
            [n - 1, n, n + 1]
        });
        for n in (0..=4096).chain(powers).chain([usize::MAX]) {
            #[allow(clippy::cast_precision_loss)]
            let nu = n as f64 * f64::EPSILON / 2.0;
            assert_eq!(gamma(n).to_bits(), (nu / (1.0 - nu)).to_bits());
        }
    }

    /// The four end products of `a * b`, as the product took them before the point
    /// shortcut: the reference the shortcut must match bit for bit.
    fn four_products(a: Ivl, b: Ivl) -> Ivl {
        let p0 = product(a.lo, b.lo);
        let rest = [
            product(a.lo, b.hi),
            product(a.hi, b.lo),
            product(a.hi, b.hi),
        ];
        let (mut lo, mut hi) = (p0, p0);
        for pi in rest {
            if pi.is_nan() {
                return Ivl::whole();
            }
            lo = cmin(lo, pi);
            hi = cmax(hi, pi);
        }
        Ivl::checked(lo, hi)
    }

    /// A product with a point operand (either side) is the four-product one bit for bit,
    /// signed zeros, infinities, NaN and subnormal products included.
    #[test]
    fn a_point_operand_gives_the_four_product_ends_bit_for_bit() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let specials = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            1e-300,
            -1e-300,
            2e-8,
            f64::MIN_POSITIVE,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            1e300,
        ];
        let mut values: Vec<f64> = specials.to_vec();
        for _ in 0..400 {
            let x = f64::from_bits(next());
            if x.is_finite() {
                values.push(x);
            }
        }
        let same =
            |x: Ivl, y: Ivl| x.lo.to_bits() == y.lo.to_bits() && x.hi.to_bits() == y.hi.to_bits();
        for &p in &values {
            let point = Ivl::from(p);
            for &a in &values {
                for &b in specials.iter().chain(values.iter().take(40)) {
                    let other = Ivl::new(a.min(b), a.max(b));
                    let (x, y) = (other * point, four_products(other, point));
                    assert!(same(x, y), "{other:?} * {point:?}: {x:?} against {y:?}");
                    let (x, y) = (point * other, four_products(point, other));
                    assert!(same(x, y), "{point:?} * {other:?}: {x:?} against {y:?}");
                }
            }
        }
    }

    /// The integer product is the floating one bit for bit, over every pair of binades
    /// whose product can be subnormal (random significands and signs, a fixed seed), on
    /// both sides of that window, and on the special values.
    #[test]
    fn the_product_is_the_floating_one_bit_for_bit() {
        let same = |a: f64, b: f64| {
            let (p, e) = (product(a, b), a * b);
            assert!(
                p.to_bits() == e.to_bits() || (p.is_nan() && e.is_nan()),
                "{a:e} * {b:e}: {p:e} against {e:e}"
            );
        };
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for ea in (1_u64..1030).step_by(7) {
            for d in 960_u64..1030 {
                let Some(eb) = d.checked_sub(ea).filter(|&e| (1..0x7ff).contains(&e)) else {
                    continue;
                };
                for _ in 0..40 {
                    let a = f64::from_bits((next() & (1 << 63)) | (ea << 52) | (next() >> 12));
                    let b = f64::from_bits((next() & (1 << 63)) | (eb << 52) | (next() >> 12));
                    same(a, b);
                }
                // exact powers of two and all-ones significands: the ties and the edges
                same(f64::from_bits(ea << 52), f64::from_bits(eb << 52));
                same(
                    f64::from_bits((ea << 52) | ((1 << 52) - 1)),
                    f64::from_bits((eb << 52) | ((1 << 52) - 1)),
                );
                same(
                    f64::from_bits((ea << 52) | (1 << 51)),
                    f64::from_bits((eb << 52) | 1),
                );
            }
        }
        for (a, b) in [
            (0.0, 1.0e-300),
            (-0.0, 3.0),
            (f64::MIN_POSITIVE, 0.5),
            (f64::MIN_POSITIVE / 8.0, 3.0),
            (1.0e-300, 1.0e-10),
            (-1.0e-300, 1.0e-300),
            (f64::INFINITY, 1.0e-300),
            (f64::NAN, 1.0),
            (1.0e-160, 1.0e-160),
        ] {
            same(a, b);
            same(b, a);
        }
    }

    /// The integer widening is the floating expression bit for bit: over every binade
    /// from the least normal number to past the threshold (random significands, a fixed
    /// seed), at the ends, and on the special values.
    #[test]
    fn the_widening_is_the_expression_bit_for_bit() {
        let expr = |x: f64| x.abs() * WIDEN_REL + WIDEN_ABS;
        let same = |x: f64| {
            let (w, e) = (widening(x), expr(x));
            assert!(
                w.to_bits() == e.to_bits() || (w.is_nan() && e.is_nan()),
                "{x:e}: {w:e} against {e:e}"
            );
        };
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        // biased exponents 1 (the least normal binade) to 60 (about 1e-290)
        for e in 1_u64..=60 {
            for _ in 0..20_000 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let x = f64::from_bits((e << 52) | (seed & ((1 << 52) - 1)));
                same(x);
                same(-x);
            }
            same(f64::from_bits(e << 52));
            same(f64::from_bits((e << 52) | ((1 << 52) - 1)));
        }
        for x in [
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            f64::MIN_POSITIVE / 4.0,
            f64::from_bits(1),
            f64::from_bits((1 << 52) - 1),
            1.0e-310,
            -3.0e-320,
            WIDEN_TINY,
            f64::from_bits(WIDEN_TINY.to_bits() - 1),
            1.0e-300,
            -1.0e-300,
            1.0,
            f64::INFINITY,
            f64::NAN,
        ] {
            same(x);
        }
    }

    /// The significand and the biased exponent of a positive finite `x`: `x = m 2^(e - 1075)`.
    fn significand_exponent(x: f64) -> (u64, u64) {
        let bits = x.to_bits();
        let e = (bits >> 52) & 0x7ff;
        let f = bits & ((1 << 52) - 1);
        if e == 0 { (f, 1) } else { (f | (1 << 52), e) }
    }

    /// The inverse of an odd `m` modulo `2^64` (Newton's iteration, each step doubling the
    /// bits that are right, from 3).
    fn inverse_odd(m: u64) -> u64 {
        let mut x = m;
        for _ in 0..6 {
            x = x.wrapping_mul(2_u64.wrapping_sub(m.wrapping_mul(x)));
        }
        x
    }

    fn xorshift(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    /// The widening is the expression bit for bit where its rounding is hardest: products
    /// `a WIDEN_REL` that lie on a half unit of the subnormal grid, or a few units of their
    /// last place beside one, and subnormal products whose sum with `WIDEN_ABS` lies on a
    /// half unit of its last place, or beside one.
    #[test]
    fn the_widening_rounds_its_ties_as_the_expression_does() {
        let expr = |x: f64| x * WIDEN_REL + WIDEN_ABS;
        let mut seed = 0x51f1_5eed_0bad_cafe_u64;
        let (mc, ec) = significand_exponent(WIDEN_REL);
        let twos = mc.trailing_zeros();
        let inv = inverse_odd(mc >> twos);
        let mut met = 0;
        // first rounding: a ma mc 2^(ea + ec - 1076) units, a tie where the last
        // sh = 1076 - ea - ec bits of ma mc are 1 then 0s (ma below 2^53 reaches sh <= 52)
        for ea in 1_u64..60 {
            let Some(sh) = 1076_u64
                .checked_sub(ea + ec)
                .filter(|&s| s > u64::from(twos) + 1 && s <= 52)
            else {
                continue;
            };
            let sh_odd = sh - u64::from(twos);
            for delta in [-2_i64, -1, 0, 1, 2] {
                for _ in 0..200 {
                    let half = 1_u64 << (sh - 1);
                    let want = half.wrapping_add_signed(delta << twos) >> twos;
                    let low = want.wrapping_mul(inv) & ((1 << sh_odd) - 1);
                    let high = xorshift(&mut seed) & ((1 << 52) - 1) & !((1 << sh_odd) - 1);
                    let ma = (1 << 52) | high | low;
                    let a = f64::from_bits((ea << 52) | (ma & ((1 << 52) - 1)));
                    if (u128::from(ma) * u128::from(mc)) & ((1 << sh) - 1) == u128::from(half) {
                        met += 1;
                    }
                    let (w, e) = (widening(a), expr(a));
                    assert_eq!(w.to_bits(), e.to_bits(), "{a:e}: {w:e} against {e:e}");
                }
            }
        }
        assert!(met > 0, "no product met a tie of the first rounding");
        // second rounding: n units of 2^-1074 against WIDEN_ABS's last place, 2^(ef - 1075),
        // a tie where the last ef - 1 bits of n are 1 then 0s
        let (_, ef) = significand_exponent(WIDEN_ABS);
        let sh2 = ef - 1;
        let mut met = 0;
        for delta in [-1_i64, 0, 1] {
            for _ in 0..2_000 {
                let above = xorshift(&mut seed) % (1 << (51 - sh2));
                let n = ((above << sh2) | (1 << (sh2 - 1))).wrapping_add_signed(delta);
                // a with a WIDEN_REL closest to n units, worked out on scaled numbers
                #[allow(clippy::cast_precision_loss)]
                let a = (n as f64 * pow2(-474) / WIDEN_REL) * pow2(-600);
                for a in [
                    a,
                    f64::from_bits(a.to_bits() + 1),
                    f64::from_bits(a.to_bits() - 1),
                ] {
                    if (a * WIDEN_REL).to_bits() & ((1 << sh2) - 1) == 1 << (sh2 - 1) {
                        met += 1;
                    }
                    let (w, e) = (widening(a), expr(a));
                    assert_eq!(w.to_bits(), e.to_bits(), "{a:e}: {w:e} against {e:e}");
                }
            }
        }
        assert!(met > 0, "no product met a tie of the second rounding");
    }

    /// The product is the floating one bit for bit where its rounding to the subnormal grid
    /// is hardest: exact products on a half unit of the grid, and the nearest products on
    /// either side of one that the factors' significands can make, with every sign.
    #[test]
    fn the_product_rounds_its_ties_as_the_floating_one_does() {
        let mut seed = 0x7e57_ab1e_d00d_f00d_u64;
        let mut met = 0;
        // ma mb 2^(ea + eb - 1076) units of 2^-1074: sh = 1076 - ea - eb from 53 (ea + eb =
        // 1023) up; ma = 2^v oa with v = sh - 50 so that mb's last 50 bits are solved for
        for sh in 53_u64..=101 {
            let v = sh - 50;
            for delta in [-1_i64, 0, 1] {
                for _ in 0..100 {
                    let above_v = xorshift(&mut seed) & ((1 << 52) - 1) & !((1 << (v + 1)) - 1);
                    let ma = (1 << 52) | above_v | (1 << v);
                    let oa = ma >> v;
                    let half = 1_u128 << (sh - 1);
                    let want = (half as i128 + i128::from(delta) * (1_i128 << v)) as u128;
                    let want = u64::try_from((want >> v) & ((1 << 50) - 1)).unwrap_or(0);
                    let low = want.wrapping_mul(inverse_odd(oa)) & ((1 << 50) - 1);
                    let high = xorshift(&mut seed) & ((1 << 52) - 1) & !((1 << 50) - 1);
                    let mb = (1 << 52) | high | low;
                    if (u128::from(ma) * u128::from(mb)) & ((1 << sh) - 1) == half {
                        met += 1;
                    }
                    let sum = 1076 - sh;
                    let ea = 1 + xorshift(&mut seed) % (sum - 1);
                    let eb = sum - ea;
                    for signs in 0..4_u64 {
                        let a = f64::from_bits(
                            ((signs & 1) << 63) | (ea << 52) | (ma & ((1 << 52) - 1)),
                        );
                        let b = f64::from_bits(
                            ((signs >> 1) << 63) | (eb << 52) | (mb & ((1 << 52) - 1)),
                        );
                        let (p, e) = (product(a, b), a * b);
                        assert_eq!(
                            p.to_bits(),
                            e.to_bits(),
                            "{a:e} * {b:e}: {p:e} against {e:e}"
                        );
                    }
                }
            }
        }
        assert!(met > 0, "no product met a tie");
    }

    #[test]
    fn operations_enclose_their_exact_results() {
        let a = Ivl::new(1.0, 2.0);
        let b = Ivl::new(-3.0, 0.5);
        let s = a + b;
        assert!(s.lo < -2.0 && s.hi > 2.5);
        let d = a - b;
        assert!(d.lo < 0.5 && d.hi > 5.0);
        let m = a * b;
        assert!(m.lo < -6.0 && m.hi > 1.0);
        assert!(m.lo > -6.0 - 1e-14 && m.hi < 1.0 + 1e-14);
        // 1 / 3 is not a double: the quotient's interval straddles it
        let q = Ivl::from(1.0) / Ivl::from(3.0);
        assert!(q.lo < 1.0 / 3.0 && q.hi > 1.0 / 3.0);
        assert!(q.is_positive());
    }

    #[test]
    fn undefined_results_are_the_whole_line() {
        assert_eq!(Ivl::from(1.0) / Ivl::new(-1.0, 1.0), Ivl::whole());
        assert_eq!(Ivl::new(-2.0, -1.0).sqrt(), Ivl::whole());
        assert_eq!(Ivl::whole() * Ivl::from(0.0), Ivl::whole());
        assert_eq!(Ivl::from(f64::NAN) + Ivl::from(1.0), Ivl::whole());
        // a NaN in the first product is kept by std::min and caught by sm_Checked
        assert_eq!(Ivl::new(f64::NAN, 1.0) * Ivl::from(2.0), Ivl::whole());
    }

    #[test]
    fn ulp_operations_enclose_one_ulp_outward_and_keep_exact_identities() {
        // 0.1 + 0.2 rounds to 0.30000000000000004; the exact sum of the two doubles is
        // within one ulp of it
        let s = Ivl::from(0.1).add_ulp(Ivl::from(0.2));
        let r: f64 = 0.1 + 0.2;
        assert_eq!(s.hi, f64::from_bits(r.to_bits() + 1));
        assert_eq!(s.lo, f64::from_bits(r.to_bits() - 1));
        let q = Ivl::from(1.0).div_ulp(Ivl::from(3.0));
        assert!(q.lo < 1.0 / 3.0 && q.hi > 1.0 / 3.0);
        assert_eq!(Ivl::from(1.0).div_ulp(Ivl::new(-1.0, 1.0)), Ivl::whole());
        let m = Ivl::new(1.0, 2.0).mul_ulp(Ivl::new(-3.0, 0.5));
        assert!(m.lo < -6.0 && m.hi > 1.0 && m.lo > -6.0 - 1e-14 && m.hi < 1.0 + 1e-14);
        // exact identities stay exact
        let x = Ivl::new(0.3, 0.7);
        assert_eq!(x.add_ulp(Ivl::from(0.0)), x);
        assert_eq!(x.mul_ulp(Ivl::from(1.0)), x);
        assert_eq!(x.mul_ulp(Ivl::from(0.0)), Ivl::from(0.0));
        assert_eq!(x.div_ulp(Ivl::from(1.0)), x);
        assert_eq!(Ivl::from(0.3).sub_ulp(Ivl::from(0.3)), Ivl::from(0.0));
        assert_eq!(Ivl::from(0.3).div_ulp(Ivl::from(0.3)), Ivl::from(1.0));
        // a wide interval minus itself holds every difference of its numbers
        let d = x.sub_ulp(x);
        assert!(d.lo < 0.3 - 0.7 && d.hi > 0.7 - 0.3);
        // not finite: the whole line, even times an exact 0
        assert_eq!(Ivl::whole().mul_ulp(Ivl::from(0.0)), Ivl::whole());
        assert_eq!(
            Ivl::from(f64::MAX).add_ulp(Ivl::from(f64::MAX)),
            Ivl::whole()
        );
        assert_eq!(next_up(-0.0), f64::from_bits(1));
        assert_eq!(next_up(-f64::from_bits(1)), -0.0);
        assert_eq!(next_up(f64::MAX), f64::INFINITY);
    }

    #[test]
    fn certified_tangent_refuses_intervals_outside_its_local_range() {
        assert_eq!(tan_certified(Ivl::new(0.0, 2.0)), Ivl::whole());
        let zero = tan_certified(Ivl::from(0.0));
        assert!(zero.is_finite() && zero.lo <= 0.0 && zero.hi >= 0.0);
    }

    #[test]
    fn square_leaves_undefined_bounds_unbounded() {
        assert_eq!(Ivl::new(1.0, f64::NAN).square(), Ivl::whole());
        assert_eq!(Ivl::new(2.0, 1.0).square(), Ivl::whole());
    }

    #[test]
    fn tight_root_and_norm_keep_extreme_magnitudes() {
        assert_eq!(Ivl::from(0.0).sqrt_ulp(), Ivl::from(0.0));
        assert_eq!(Ivl::new(-2.0, -1.0).sqrt_ulp(), Ivl::whole());
        let min = f64::from_bits(1);
        let root = Ivl::from(min).sqrt_ulp();
        let exact = f64::from_bits(486_u64 << 52); // 2^-537
        assert!(root.lo <= exact && exact <= root.hi);
        for e in [423_u64, 1023, 1623] {
            let x = f64::from_bits(e << 52);
            let len = norm3_upper([3.0 * x, 4.0 * x, 0.0]);
            assert!(5.0 * x <= len && len < (5.0 + 1.0e-13) * x);
        }
        assert!(norm3_upper([min, 0.0, 0.0]) >= min);
        assert_eq!(norm3_upper([0.0; 3]), 0.0);
        assert_eq!(norm3_upper([f64::NAN, 1.0, 1.0]), f64::INFINITY);
    }

    #[test]
    fn sqrt_mag_mid_hull() {
        let r = Ivl::new(-1.0, 4.0).sqrt();
        assert!(r.lo < 0.0 && r.lo > -1e-299 && r.hi > 2.0 && r.hi < 2.0 + 1e-15);
        assert_eq!(Ivl::new(-3.0, 2.0).mag(), 3.0);
        assert_eq!(Ivl::new(-3.0, 2.0).mid(), -0.5);
        assert_eq!(
            Ivl::new(0.0, 1.0).hull(Ivl::new(-1.0, 0.5)),
            Ivl::new(-1.0, 1.0)
        );
    }

    /// The Taylor steps by kept reciprocals are the steps by division, bit for bit, at
    /// points and on intervals across the local range.
    #[test]
    fn kept_taylor_steps_are_the_divisions() {
        fn divided(x: Ivl) -> (Ivl, Ivl) {
            let square = x * x;
            let (mut sine, mut cosine, mut st, mut ct) = (x, Ivl::from(1.0), x, Ivl::from(1.0));
            for n in 1..=20_u32 {
                st = st * square / Ivl::from(f64::from(2 * n * (2 * n + 1)));
                ct = ct * square / Ivl::from(f64::from((2 * n - 1) * 2 * n));
                if n % 2 == 0 {
                    sine = sine + st;
                    cosine = cosine + ct;
                } else {
                    sine = sine - st;
                    cosine = cosine - ct;
                }
            }
            let sr = (st * square / Ivl::from(42.0 * 43.0)).mag();
            let cr = (ct * square / Ivl::from(41.0 * 42.0)).mag();
            (sine + Ivl::new(-sr, sr), cosine + Ivl::new(-cr, cr))
        }
        let bits = |(s, c): (Ivl, Ivl)| [s.lo, s.hi, c.lo, c.hi].map(f64::to_bits);
        for i in -1500..=1500 {
            let x = f64::from(i) * 1.0e-3 + 1.0e-7;
            for x in [Ivl::from(x), Ivl::new(x, x + 1.0e-9), Ivl::new(x - 0.2, x)] {
                if x.mag() <= 1.5 {
                    assert_eq!(bits(sin_cos_local(x)), bits(divided(x)), "{x:?}");
                }
            }
        }
        for x in [0.0, -0.0, 1.0e-300, -1.0e-200, 1.5, -1.5] {
            assert_eq!(
                bits(sin_cos_local(Ivl::from(x))),
                bits(divided(Ivl::from(x)))
            );
        }
    }

    /// Fast paths in [`widening`], [`product`], and [`Ivl::mul`] match the unoptimized
    /// four-product / `widening_tiny` reference bit for bit across all sign quadrants,
    /// signed zeros, tiny/subnormal thresholds, infinities, NaNs, and reversed intervals.
    #[test]
    fn optimized_interval_ops_match_reference_bit_for_bit() {
        fn ref_widening(x: f64) -> f64 {
            let a = x.abs();
            if a > 0.0 && a < WIDEN_TINY {
                return widening_tiny(a);
            }
            a * WIDEN_REL + WIDEN_ABS
        }
        fn ref_product(a: f64, b: f64) -> f64 {
            let (ba, bb) = (a.to_bits(), b.to_bits());
            let (ea, eb) = ((ba >> 52) & 0x7ff, (bb >> 52) & 0x7ff);
            if (ea + eb).wrapping_sub(970) >= 54 || ea == 0 || eb == 0 {
                return a * b;
            }
            product_subnormal(a, b).unwrap_or(a * b)
        }
        fn ref_mul(a: Ivl, b: Ivl) -> Ivl {
            let p0 = ref_product(a.lo, b.lo);
            let rest = [
                ref_product(a.lo, b.hi),
                ref_product(a.hi, b.lo),
                ref_product(a.hi, b.hi),
            ];
            let mut lo = p0;
            let mut hi = p0;
            for pi in rest {
                if pi.is_nan() {
                    return Ivl::whole();
                }
                lo = cmin(lo, pi);
                hi = cmax(hi, pi);
            }
            if lo.is_nan() || hi.is_nan() {
                Ivl::whole()
            } else {
                Ivl::new(lo - ref_widening(lo), hi + ref_widening(hi))
            }
        }

        assert_eq!(WIDEN_AT_ABS.to_bits(), widening_tiny(WIDEN_ABS).to_bits());
        assert_eq!(
            WIDEN_AT_2ABS.to_bits(),
            widening_tiny(2.0 * WIDEN_ABS).to_bits()
        );
        let vals = [
            f64::NEG_INFINITY,
            -1.0e200,
            -3.5,
            -1.5e-154,
            -1.0e-154,
            -1.0e-200,
            -9.0e-293,
            -2.0e-300,
            -1.0e-300,
            -1.7e-301,
            -1.0e-310,
            -f64::MIN_POSITIVE,
            -f64::from_bits(1),
            -0.0,
            0.0,
            f64::from_bits(1),
            f64::MIN_POSITIVE,
            1.0e-310,
            1.7e-301,
            1.0e-300,
            2.0e-300,
            3.0e-300,
            9.0e-293,
            1.0e-200,
            1.0e-154,
            1.5e-154,
            2.25,
            1.0e200,
            f64::INFINITY,
            f64::NAN,
        ];
        for &x in &vals {
            let got = widening(x);
            let want = ref_widening(x);
            if want.is_nan() {
                assert!(got.is_nan(), "widening({x:?})");
            } else {
                assert_eq!(got.to_bits(), want.to_bits(), "widening({x:?})");
            }
        }
        for &a in &vals {
            for &b in &vals {
                let got = product(a, b);
                let want = ref_product(a, b);
                if want.is_nan() {
                    assert!(got.is_nan(), "product({a:?}, {b:?})");
                } else {
                    assert_eq!(got.to_bits(), want.to_bits(), "product({a:?}, {b:?})");
                }
            }
        }
        let ivls = [
            Ivl::new(0.0, 0.0),
            Ivl::new(-0.0, 0.0),
            Ivl::new(-0.0, -0.0),
            Ivl::new(0.0, 2.5),
            Ivl::new(-2.5, 0.0),
            Ivl::new(1.0, 3.0),
            Ivl::new(-3.0, -1.0),
            Ivl::new(-2.0, 3.0),
            Ivl::new(-1.0e-300, 1.0e-300),
            Ivl::new(0.0, 1.0e-300),
            Ivl::new(1.0e-300, 1.0e-154),
            Ivl::new(-1.0e-154, 1.0e-300),
            Ivl::new(f64::NEG_INFINITY, -1.0),
            Ivl::new(0.0, f64::INFINITY),
            Ivl::new(f64::NEG_INFINITY, 0.0),
            Ivl::new(1.0, f64::INFINITY),
            Ivl::whole(),
            Ivl::new(3.0, 1.0),
            Ivl::new(f64::NAN, 1.0),
            Ivl::new(1.0, f64::NAN),
            Ivl::from(2.5),
            Ivl::from(-1.0e-300),
            Ivl::from(0.0),
            Ivl::from(f64::INFINITY),
        ];
        for &a in &ivls {
            for &b in &ivls {
                let got = a * b;
                let want = ref_mul(a, b);
                assert_eq!(
                    [got.lo.to_bits(), got.hi.to_bits()],
                    [want.lo.to_bits(), want.hi.to_bits()],
                    "mul({a:?}, {b:?}): got={got:?} want={want:?}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
