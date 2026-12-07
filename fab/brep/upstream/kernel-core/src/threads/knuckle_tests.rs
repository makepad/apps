
    use super::*;

    #[test]
    fn sixty_four_sizes_forty_and_twenty_four() {
        assert_eq!(all_threads().len(), 64);
        assert_eq!(Series::One.threads().len(), 40);
        assert_eq!(Series::Two.threads().len(), 24);
    }

    #[test]
    fn the_series_do_not_overlap() {
        for d in 0..=u16::from(u8::MAX) {
            let n = Series::ALL
                .iter()
                .filter(|s| s.runs().iter().any(|r| r.holds(d)))
                .count();
            assert!(n <= 1, "{d}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
