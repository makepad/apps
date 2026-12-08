
    use super::*;

    #[test]
    fn series_sizes() {
        assert_eq!(sizes(Series::G).len(), 24);
        assert_eq!(sizes(Series::R).len(), 15);
        assert_eq!(sizes(Series::Rp), sizes(Series::Rc));
        assert!(sizes(Series::Npt).is_empty());
        assert_eq!(Turns::quarters(11).label(), "2 3/4");
        assert_eq!(Turns::quarters(4).label(), "1");
        assert_eq!(Turns::quarters(3).label(), "3/4");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
