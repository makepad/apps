
    use super::*;

    #[test]
    fn series_have_the_database_counts() {
        let counts: Vec<usize> = Series::ALL.iter().map(|s| s.threads().len()).collect();
        assert_eq!(
            counts,
            vec![33, 24, 25, 22, 41, 48, 50, 57, 29, 18, 10, 130]
        );
    }

    /// The membership test that `Thread::new` and `find` use agrees with the listing, over every size of the grids
    /// and beyond, at every whole and half number of threads per inch up to 100.
    #[test]
    fn membership_agrees_with_the_lists() {
        let lists: Vec<Vec<(Size, Tpi)>> = Series::ALL.iter().map(|s| members(*s)).collect();
        let mut sizes: Vec<u32> = (0..=12).map(number_units).collect();
        sizes.extend((1..=200).map(s16));
        sizes.extend(UNS_EXTRA.iter().map(|(u, _)| *u));
        sizes.extend([3900, 1, 6249, 6251]);
        sizes.sort_unstable();
        sizes.dedup(); // #5 is 2/16 in, and the extra special sizes are on the grid
        let mut found = 0;
        for (s, list) in Series::ALL.iter().zip(&lists) {
            for &u in &sizes {
                for h in 1..=200 {
                    let p = (Size::from_ten_thousandths(u), Tpi::from_halves(h));
                    assert_eq!(is_member(*s, p), list.contains(&p), "{s} {u} {h}");
                    found += usize::from(is_member(*s, p));
                }
            }
        }
        assert_eq!(found, 487);
    }

    #[test]
    fn tpi_is_exact_for_every_value() {
        assert_eq!(Tpi::whole(40000).value(), 40000.0);
        assert_eq!(Tpi::whole(u16::MAX).value(), 65535.0);
        assert_eq!(Tpi::from_halves(65535).value(), 32767.5);
        assert_eq!(Tpi::from_halves(u32::MAX).value(), 2147483647.5);
        assert_eq!(Tpi::whole(4).label(Spelling::Spaced), "4");
        assert_eq!(Tpi::from_halves(9).label(Spelling::Spaced), "4 1/2");
    }

    #[test]
    fn designations_parse_in_either_spelling() {
        for t in all_threads() {
            for sp in [Spelling::Spaced, Spelling::Hyphenated] {
                assert_eq!(Thread::from_designation(&t.designation_spelled(sp)), Ok(t));
            }
            assert_eq!(Thread::from_designation(&oracle::designation(t)), Ok(t));
        }
        assert_eq!(
            Thread::from_designation("  1/4-20   unc ").map(Thread::designation),
            Ok("1/4-20 UNC".to_string())
        );
        for bad in [
            "",
            "UNC",
            "1/4-21 UNC",
            "1/4-20 UNF",
            "1/4-20",
            "#10-24 UN",
            "\u{0}",
            "1/4-20 UNC-2A",
        ] {
            assert!(Thread::from_designation(bad).is_err(), "{bad:?}");
        }
    }

    /// The handbook's sentence on table 2.21: 14 secondary 4UN sizes over 2.5 in, 8 6UN sizes over 5 in, 16 8UN
    /// sizes over 4 in.
    #[test]
    fn sizes_omitted_from_table_2_21() {
        let omitted: Vec<Thread> = all_threads()
            .into_iter()
            .filter(|t| t.omitted_from_table_2_21())
            .collect();
        let count = |s: Series| omitted.iter().filter(|t| t.series == s).count();
        assert_eq!(
            (count(Series::Un4), count(Series::Un6), count(Series::Un8)),
            (14, 8, 16)
        );
        assert_eq!(omitted.len(), 38);
        let t = find(5.625, 4.0).unwrap();
        assert!(t.omitted_from_table_2_21() && !t.printed_in(Class::B2));
        assert_eq!(
            t.limits(Class::B2).unwrap().provenance,
            Provenance::HandbookConstruction
        );
        for (d, n) in [(2.5, 4.0), (2.75, 4.0), (5.0, 6.0), (4.0, 8.0)] {
            let t = find(d, n).unwrap();
            assert!(
                !t.omitted_from_table_2_21() && t.printed_in(Class::A2),
                "{t}"
            );
        }
    }

    #[test]
    fn labels() {
        let t = find(1.125, 7.0).unwrap();
        assert_eq!(t.designation(), "1 1/8-7 UNC");
        assert_eq!(find(2.0, 4.5).unwrap().designation(), "2-4 1/2 UNC");
        assert_eq!(find(1.1875, 18.0).unwrap().designation(), "1 3/16-18 UNEF");
        assert_eq!(
            find(1.1875, 18.0)
                .unwrap()
                .designation_spelled(Spelling::Hyphenated),
            "1-3/16-18 UNEF"
        );
        assert_eq!(
            find(2.0, 4.5)
                .unwrap()
                .designation_spelled(Spelling::Hyphenated),
            "2-4-1/2 UNC"
        );
        assert_eq!(find(0.39, 27.0).unwrap().designation(), "0.390-27 UNS");
        assert_eq!(find(1.0625, 12.0).unwrap().designation(), "1 1/16-12 UN");
        assert_eq!(find(1.375, 24.0).unwrap().nominal(), "1 3/8");
        assert_eq!(find(1.125, 10.0).unwrap().nominal(), "1 1/8");
        assert_eq!(find(1.125, 10.0).unwrap().to_string(), "1 1/8-10 UNS");
        assert_eq!(
            oracle::designation(find(1.1875, 18.0).unwrap()),
            "1-3/16-18 UNEF"
        );
        assert_eq!(oracle::nominal(find(1.375, 24.0).unwrap()), "1-3/8");
        assert_eq!(Series::Un16.to_string(), "16UN");
        assert_eq!(Class::B3.to_string(), "3B");
        assert_eq!(Size::parse("1 1/8"), Size::sixteenths(18));
        assert_eq!(Size::parse("1-1/8"), Size::sixteenths(18));
        assert_eq!(Size::parse("#10"), Size::number(10));
        assert_eq!(Size::parse("0.390"), Some(Size::from_ten_thousandths(3900)));
        assert_eq!(Size::parse("1/0"), None);
        assert_eq!(Size::parse("x"), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
