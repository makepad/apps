
    use super::*;

    #[test]
    fn series_counts() {
        let counts: Vec<usize> = Series::ALL.iter().map(|s| s.threads().len()).collect();
        assert_eq!(counts, vec![23, 21, 8, 19, 20]);
    }

    #[test]
    fn nearest_standard_size_ties_to_the_smaller() {
        assert_eq!(nearest_standard_size(0.28125), 0.25);
        assert_eq!(nearest_standard_size(0.1), 0.099);
        assert_eq!(nearest_standard_size(100.0), 6.0);
    }

    #[test]
    fn labels() {
        assert_eq!(decimal_label(22, 10), "2.2");
        assert_eq!(decimal_label(20, 10), "2");
        assert_eq!(decimal_label(45, 100), "0.45");
        assert_eq!(decimal_label(150, 100), "1.5");
        assert_eq!(decimal_label(105, 100), "1.05");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
