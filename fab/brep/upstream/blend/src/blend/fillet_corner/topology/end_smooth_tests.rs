
    use super::tilts_past;
    use core::f64::consts::FRAC_PI_2;

    /// A square crease whose `off` rounds an ulp or a few past 1 is past every angle below a
    /// right angle, as an `off` of exactly 1 is (#36015); a NaN `off` is past none, as before.
    #[test]
    fn an_off_rounded_past_one_is_a_right_angle() {
        let over = [1.0, 1.0 + f64::EPSILON, 1.0 + 4.0 * f64::EPSILON];
        for off in over {
            for angle in [0.0, 0.1, 1.0, FRAC_PI_2 - 1e-9] {
                assert!(tilts_past(off, angle), "off {off:e}, angle {angle}");
            }
            assert!(
                !tilts_past(off, FRAC_PI_2),
                "off {off:e} is a right angle, not more"
            );
        }
        assert!(
            tilts_past(0.5, 0.5) && !tilts_past(0.5, 0.6),
            "below 1 it is asin, as before"
        );
        assert!(!tilts_past(f64::NAN, 0.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
