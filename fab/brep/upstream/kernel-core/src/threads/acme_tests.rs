
    use super::*;

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("1 1/8"), Some(11250));
        assert_eq!(parse_size("1-1/8"), Some(11250));
        assert_eq!(parse_size("1/4"), Some(2500));
        assert_eq!(parse_size("5"), Some(50000));
        assert_eq!(parse_size("3.590"), Some(35900));
        assert_eq!(parse_size("."), None);
        assert_eq!(parse_size("1/3"), None);
        assert_eq!(inch_fraction_label(11250, " ").as_deref(), Some("1 1/8"));
        assert_eq!(inch_decimal_label(35900, 3), "3.590");
    }

    #[test]
    fn table_order_is_the_handbooks() {
        assert_eq!(Quantity::MajorMin.table_order(Side::Internal), 0);
        assert_eq!(Quantity::MajorMax.table_order(Side::Internal), 1);
        assert_eq!(Quantity::MajorMax.table_order(Side::External), 0);
        assert_eq!(Quantity::PitchMin.table_order(Side::External), 5);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
