
    use super::*;
    use cad_geom::det::DetMath;

    /// Each operation holds its exact result (checked with a fused multiply-add, which rounds
    /// once, so its sign is the exact one's), including where it rounds below the normal range or
    /// to zero, and where `1 − α` loses most of α's digits; and a midpoint is held even there.
    #[test]
    fn every_operation_holds_its_exact_result() {
        let holds = |x: Interval, k: f64, target: f64| x.lo.mul_add(k, -target) <= 0.0 && x.hi.mul_add(k, -target) >= 0.0;
        let third = Interval::point(1.0).div(Interval::point(3.0));
        assert!(holds(third, 3.0, 1.0), "{third:?}");
        let tiny = Interval::point(f64::from_bits(1)).mul(Interval::point(0.5));
        assert!(tiny.lo < 0.0 && tiny.hi > 0.0, "{tiny:?}");
        // α = (1.5 − 2⁻⁵²)/1.5; the exact 1 − α is 2⁻⁵²/1.5.
        let rest = Interval::point(1.0).sub(Interval::point(1.5 - 2f64.det_powi(-52)).div(Interval::point(1.5)));
        assert!(holds(rest, 1.5, 2f64.det_powi(-52)), "{rest:?}");
        assert_eq!(Interval::point(1.0).div(Interval::ZERO), Interval::ENTIRE);
        assert!(!Interval::point(f64::MAX).add(Interval::point(f64::MAX)).is_finite());
        assert!(!Interval::point(0.0).mul(Interval::point(f64::INFINITY)).is_finite());
        // `lo/2 + hi/2` rounds the smallest subnormal to 0, outside [η, η].
        for x in [f64::from_bits(1), f64::from_bits(3)] {
            assert_eq!(Interval::point(x).mid(), x);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
