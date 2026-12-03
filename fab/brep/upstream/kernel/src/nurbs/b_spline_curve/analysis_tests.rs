
    use super::*;

    #[test]
    fn the_memo_keeps_the_newest() {
        let mut memo = AnalysisMemo::default();
        for i in 0..(MEMO_CAPACITY as u64 + 2) {
            memo.insert(vec![i], (true, Vec::new()));
        }
        assert!(memo.get(&[0]).is_none() && memo.get(&[1]).is_none());
        assert!(memo.get(&[2]).is_some());
        assert_eq!(memo.results.len(), MEMO_CAPACITY);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
