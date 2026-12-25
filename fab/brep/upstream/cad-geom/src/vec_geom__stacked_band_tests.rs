
    #[test]
    fn bands_accumulate_and_refuse_invalid_dimensions() {
        assert_eq!(
            super::stacked_bands(&[0.25, 0.0175, 1.0], 2.0),
            Some(vec![(0.0, 0.25), (0.25, 0.2675), (0.2675, 1.2675)])
        );
        for values in [&[1.0, 2.0][..], &[-1.0], &[f64::NAN], &[f64::INFINITY]] {
            assert!(super::stacked_bands(values, 2.0).is_none());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
