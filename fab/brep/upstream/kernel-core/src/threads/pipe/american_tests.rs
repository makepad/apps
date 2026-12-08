
    use super::*;

    #[test]
    fn the_tpi_rule_and_the_ranges() {
        let n: Vec<u32> = NPT_SIZES
            .iter()
            .map(|&(s, _, _)| tpi_halves(Size::sixteenths(s)).unwrap())
            .collect();
        assert_eq!(n.iter().filter(|&&h| h == 16).count(), 14);
        assert_eq!(sizes(Series::Npt).len(), 24);
        assert_eq!(sizes(Series::Nptf).len(), 12);
        assert_eq!(sizes(Series::Npsm).len(), 15);
        assert_eq!(sizes(Series::Npsl).len(), 18);
        assert_eq!(sizes(Series::Npsc).len(), 13);
        assert_eq!(sizes(Series::Npsf).len(), 7);
        assert_eq!(sizes(Series::Npsi).len(), 7);
        assert_eq!(
            NPSM_INPUTS.map(|r| r.0).to_vec(),
            sizes(Series::Npsm)
                .iter()
                .map(|s| s.in_sixteenths())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn e0_of_3_in_is_the_even_tie() {
        let b = npt_basic(Size::sixteenths(48)).unwrap();
        assert_eq!(b.e0_exact, Ratio::parse("3.340625").unwrap());
        assert_eq!(b.e0, 3.34062);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
