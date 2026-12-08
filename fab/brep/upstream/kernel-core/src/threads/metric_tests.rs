
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(mm_text(160), "1.6");
        assert_eq!(mm_text(35), "0.35");
        assert_eq!(mm_text(1000), "10");
        assert_eq!(parse_hundredths("1,6"), Some(160));
        assert_eq!(parse_hundredths("1.605"), None);
        assert_eq!(parse_hundredths("0"), None);
    }

    #[test]
    fn all_is_recommended_then_mj() {
        let joined: Vec<Class> = Class::RECOMMENDED.into_iter().chain(Class::MJ).collect();
        assert_eq!(joined, Class::ALL.to_vec());
        for c in Class::ALL {
            assert_eq!(
                Class::new(c.position, c.pitch_grade, c.crest_grade),
                Some(c)
            );
        }
    }

    /// The membership predicate and the listing agree.
    #[test]
    fn membership_and_listing_agree() {
        for s in Series::ALL {
            let listed = s.threads();
            for t in &listed {
                assert!(is_member(s, t.diameter, t.pitch));
            }
            let mut n = 0;
            for d in (10..=30000).step_by(5) {
                for p in [
                    20, 25, 30, 35, 40, 45, 50, 60, 70, 75, 80, 100, 125, 150, 175, 200, 250, 300,
                    350, 400, 450, 500, 550, 600, 800,
                ] {
                    n += usize::from(is_member(s, d, p));
                }
            }
            assert_eq!(n, listed.len(), "{s}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
