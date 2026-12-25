
    use super::*;

    /// `powi` with a run-time exponent is the same bits on every target. These are the bits of
    /// `f64::powi` on x86_64-unknown-linux-gnu, where it calls `__powidf2` (binary
    /// exponentiation). On x86_64-pc-windows-msvc `f64::powi` calls the C runtime's
    /// `pow(x, n as f64)` instead and gives `...dab7`, `...851b` and `...adb3` for the three.
    #[test]
    fn powi_is_the_same_bits_on_every_target() {
        let cases = [
            (0x3fb9_fb71_fbc5_de9d_u64, 7, 0x3e7d_c71d_726e_dab6_u64),
            (0x3fb9_fb71_fbc5_de9d, 17, 0x3c6d_aa38_9047_851a),
            (0x3fba_5ea1_87a2_ecc3, -7, 0x415f_00dd_63c4_adb6),
        ];
        for (x, n, want) in cases {
            let got = powi(f64::from_bits(x), std::hint::black_box(n));
            assert_eq!(got.to_bits(), want, "{x:#x} ^ {n}");
        }
        assert_eq!(powi(-3.0, std::hint::black_box(0)), 1.0);
        assert_eq!(
            powi(2.0, std::hint::black_box(-1023)),
            f64::from_bits(1 << 51)
        );
        // 2^1074 overflows, so its reciprocal is zero, as `__powidf2` gives it.
        assert_eq!(powi(2.0, std::hint::black_box(-1074)), 0.0);
    }

    /// Where `f64::powi` is `__powidf2`, `powi` agrees with it bit for bit.
    #[cfg(not(target_env = "msvc"))]
    #[test]
    #[allow(clippy::disallowed_methods)] // `std`'s `powi` is the reference here
    fn powi_is_powidf2_where_std_calls_it() {
        let mut x = 0.1_f64;
        for _ in 0..1000 {
            x = x * 1.0137 + 0.000123;
            for n in -20..=40 {
                let std = std::hint::black_box(x).powi(std::hint::black_box(n));
                assert_eq!(powi(x, n).to_bits(), std.to_bits(), "{x:e} ^ {n}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
