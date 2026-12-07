
    use super::*;

    #[test]
    fn the_npsh_tpi_are_those_of_npt() {
        for r in TABLE_X2.iter().filter(|r| r.series == Series::Npsh) {
            assert_eq!(r.hose_sizes.len(), 1);
            let s = Size::sixteenths(*r.hose_sizes.first().unwrap());
            assert_eq!(american::tpi_halves(s), Some(r.tpi_halves));
        }
        for r in &TABLE_X2 {
            assert!(tolerance_of(r.tpi_halves).is_some());
            assert_eq!(r.nipple_major_max.is_none(), r.series == Series::Npsh);
        }
    }

    /// "One row is computed in another order": the printed 1.8457 is D - 2h from the major diameter, and the rule
    /// of every other row gives 1.8456.
    #[test]
    fn the_kept_minor_is_worked_from_the_major() {
        let (size, halves, kept) = NIPPLE_MINOR_MAX_KEPT;
        let row = TABLE_X2
            .iter()
            .find(|r| r.hose_sizes == [size] && r.tpi_halves == halves)
            .unwrap();
        let d = Ratio::new(row.nipple_major_max.unwrap(), 10_000).unwrap();
        let (_, _, k_rule, h) = nipple_max(Start::Major(d), n_of(halves).unwrap()).unwrap();
        assert_eq!(float(k_rule).unwrap(), kept.construction);
        let from_major = rnd4((d - Ratio::int(2) * h).get()).unwrap();
        assert_eq!(from_major, Ratio::parse(kept.printed).unwrap());
        assert_eq!(float(from_major).unwrap(), kept.value);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
