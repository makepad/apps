
    use super::*;

    /// `gap < widths - rounding`, for a gap `g` and two widths of 1.
    fn proved(g: f64, rounding: f64) -> bool {
        let squared = interval::mul(&[g], &[g]).unwrap();
        let widths = interval::add(&[1.0], &[1.0]).unwrap();
        gap_proved_under(&squared, &widths, 2.0, rounding).unwrap()
    }

    /// Two bands overlap when the gap is under their widths by more than the rounding of the
    /// coordinates it was measured on, and not otherwise: an exact meeting, the 9e-16
    /// shortfall of #20450 and a shortfall of exactly the rounding are no overlap; one past
    /// it is. A rounding that reaches the widths (coordinates near 2e15 for widths of 2)
    /// proves no overlap, whatever the gap.
    #[test]
    fn a_gap_is_under_the_widths_only_past_its_rounding() {
        let rounding = crate::nurbs::math::gamma(32) * 10.0;
        assert!(!proved(2.0, rounding));
        assert!(!proved(1.999_999_999_999_999_1, rounding));
        assert!(!proved(2.0 - rounding, rounding));
        assert!(proved(2.0 - 4.0 * rounding, rounding));
        assert!(proved(1.98, rounding));
        // with no rounding the comparison is the exact one
        assert!(!proved(2.0, 0.0));
        assert!(proved(1.999_999_999_999_999_1, 0.0));
        for rounding in [2.0, 2.5, 3.0, 5.0, f64::INFINITY, f64::NAN] {
            for g in [1e-9, 0.5, 1.0, 1.9, 2.0, 3.0] {
                assert!(!proved(g, rounding), "{g} {rounding}");
            }
        }
    }

    #[test]
    fn exact_parallel_overlap_candidate_ignores_non_parallel_opposing_tilt_gate() {
        let face = FaceId::from_index(1);
        // Parallel lines with a tiny Z tilt (`1e-11`) that leaves `opposing: None`
        // still pass the exact-parallel overlap candidate check when separated by
        // less than `w_a + w_b`.
        let dir = Vec3::new(1.0, 0.0, 1e-11);
        let a = PreparedBand {
            face,
            line_point: Point3::new(0.0, 0.0, 0.0),
            line_vector: dir,
            width: 1.5,
            opposing: None,
        };
        let b = PreparedBand {
            face,
            line_point: Point3::new(0.0, 2.0, 0.0),
            line_vector: dir,
            width: 1.5,
            opposing: None,
        };
        assert!(overlap_candidate(&a, &b).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
