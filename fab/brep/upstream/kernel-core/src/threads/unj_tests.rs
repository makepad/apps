
    use super::*;

    #[test]
    fn series_have_the_table_counts() {
        let counts: Vec<usize> = Series::ALL.iter().map(|s| s.threads().len()).collect();
        assert_eq!(counts, vec![33, 24, 25, 32, 50, 57]);
        assert_eq!(all_threads().len(), 221);
    }

    /// `Thread::new` agrees with the listing over a grid of sizes and pitches.
    #[test]
    fn membership_agrees_with_the_lists() {
        let all = all_threads();
        let mut sizes: Vec<u32> = (0..=12)
            .map(|n| 600 + 130 * n)
            .chain((1..=120).map(|k| 625 * k))
            .collect();
        sizes.sort_unstable();
        sizes.dedup(); // #5 is 2/16 in
        let mut found = 0;
        for s in Series::ALL {
            for &u in &sizes {
                for h in 1..=170 {
                    let (size, tpi) = (Size::from_ten_thousandths(u), Tpi::from_halves(h));
                    let t = Thread::new(s, size, tpi);
                    assert_eq!(
                        t.is_some(),
                        all.contains(&Thread {
                            series: s,
                            size,
                            tpi
                        }),
                        "{s} {u} {h}"
                    );
                    found += usize::from(t.is_some());
                }
            }
        }
        assert_eq!(found, 221);
    }

    #[test]
    fn designations() {
        let t = find(0.25, 20.0).unwrap();
        assert_eq!(t.designation(), "0.2500-20 UNJC");
        assert_eq!(find(2.0, 4.5).unwrap().designation(), "2.0000-4.5 UNJC");
        assert_eq!(find(1.0625, 8.0).unwrap().designation(), "1.0625-8 UNJ");
        assert_eq!(
            find(0.073, 64.0)
                .unwrap()
                .designation_fractional(Spelling::Spaced),
            "#1-64 UNJC"
        );
        for t in all_threads() {
            for text in [
                t.designation(),
                t.designation_fractional(Spelling::Spaced),
                t.designation_fractional(Spelling::Hyphenated),
                oracle::designation(t),
            ] {
                assert_eq!(Thread::from_designation(&text), Ok(t), "{text}");
            }
        }
        for good in [
            ".25-20 UNJC",
            "1/4-20unjc",
            "  1/4-20   unjc ",
            "2-4 1/2 UNJC",
            "2-4-1/2 UNJC",
            "1 1/8-7 UNJC",
        ] {
            assert!(Thread::from_designation(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "UNJC",
            "1/4-20 UNC",
            "1/4-20 UNJF",
            "1/4-20",
            "1-8 UNJ",
            "4.125-8 UNJ",
            "1/4-20 UNJC-3A",
            "-20 UNJC",
        ] {
            assert!(Thread::from_designation(bad).is_err(), "{bad:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
