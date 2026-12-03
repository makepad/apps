
    use super::*;

    #[test]
    fn rim_rounding_preserves_ieee_neighbors_and_refuses_nonfinite_enclosures() {
        let sign = 1_u64 << 63;
        for zero in [0.0_f64, -0.0] {
            assert_eq!(next_up(zero).to_bits(), 1);
            assert_eq!(next_down(zero).to_bits(), sign | 1);
        }
        for value in [1.0_f64, f64::MIN_POSITIVE] {
            assert_eq!(next_up(value).to_bits(), value.to_bits() + 1);
            assert_eq!(next_down(value).to_bits(), value.to_bits() - 1);
            assert_eq!(next_up(-value).to_bits(), (-value).to_bits() - 1);
            assert_eq!(next_down(-value).to_bits(), (-value).to_bits() + 1);
        }
        assert_eq!(next_up(f64::NEG_INFINITY), -f64::MAX);
        assert_eq!(next_down(f64::INFINITY), f64::MAX);
        assert_eq!(next_up(f64::MAX), f64::INFINITY);
        assert_eq!(next_down(-f64::MAX), f64::NEG_INFINITY);
        assert_eq!(next_up(f64::INFINITY), f64::INFINITY);
        assert_eq!(next_down(f64::NEG_INFINITY), f64::NEG_INFINITY);
        for bits in [0x7ff8_0123_4567_89ab, 0xfff8_0123_4567_89ab] {
            let nan = f64::from_bits(bits);
            assert_eq!(next_up(nan).to_bits(), bits);
            assert_eq!(next_down(nan).to_bits(), bits);
            let enclosure = Interval::rounded(nan, 0.0);
            assert_eq!(
                [enclosure.lo, enclosure.hi],
                [f64::NEG_INFINITY, f64::INFINITY]
            );
        }
        let zero = Interval::rounded(0.0, 0.0);
        assert_eq!([zero.lo.to_bits(), zero.hi.to_bits()], [sign | 1, 1]);
    }

    #[test]
    fn rim_span_count_refuses_zero_degree_and_incomplete_bezier_packing() {
        let controls = [[0.0, 0.0, 0.0, 1.0]; 4];
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let zero = [(
            [0.0, 1.0],
            Curve {
                degree: 0,
                knots: &knots,
                ctrl: &controls,
            },
        )];
        let refused = spans(&zero, false, &mut 1_000).err().unwrap();
        assert_eq!(refused.nurbs_failure(), Some(&NurbsFailure::Input));
        assert!(!refused.is_defect());
        let limit = charge(&mut 0, 1).unwrap_err();
        assert_eq!(limit.nurbs_failure(), Some(&NurbsFailure::Storage));
        assert!(!limit.is_defect());
        let incomplete = [(
            [0.0, 1.0],
            Curve {
                degree: 2,
                knots: &knots,
                ctrl: &controls,
            },
        )];
        assert!(spans(&incomplete, false, &mut 1000).is_err());
    }

    #[test]
    fn rational_gap_covers_mismatched_breaks_reversal_and_interior_deviation() {
        let knots = [0.0, 0.0, 1.0, 1.0];
        let first = [[0.0, 0.0, 0.0, 1.0], [2.0, 0.0, 0.0, 1.0]];
        let a = [[2.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]];
        let b = [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]];
        let first = [(
            [0.0, 1.0],
            Curve {
                degree: 1,
                knots: &knots,
                ctrl: &first,
            },
        )];
        let second = [
            (
                [0.0, 0.5],
                Curve {
                    degree: 1,
                    knots: &knots,
                    ctrl: &a,
                },
            ),
            (
                [0.5, 1.0],
                Curve {
                    degree: 1,
                    knots: &knots,
                    ctrl: &b,
                },
            ),
        ];
        assert!(
            rational_rim_gap(&first, &second, [false, true], 1e-7, &mut 2_000_000)
                .unwrap()
                .unwrap()
                < 1e-8
        );
        assert_eq!(
            rational_rim_gap(&first, &second, [false, false], 1e-7, &mut 2_000_000).unwrap(),
            None
        );
        assert!(rational_rim_gap(&first, &second, [false, true], 1e-7, &mut 0).is_err());
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let controls = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.1, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0],
        ];
        let bowed = [(
            [0.0, 1.0],
            Curve {
                degree: 2,
                knots: &knots,
                ctrl: &controls,
            },
        )];
        assert_eq!(
            rational_rim_gap(&first, &bowed, [false; 2], 0.001, &mut 2_000_000).unwrap(),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
