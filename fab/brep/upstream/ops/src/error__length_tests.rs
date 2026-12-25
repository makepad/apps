
    use super::reads_alike;

    #[test]
    fn lengths_read_alike_to_six_decimals() {
        for alike in [(5.0, 5.0), (4.999_999_9, 5.0), (3_999.999_999_9, 4_000.0)] {
            assert!(reads_alike(alike.0, alike.1), "{alike:?}");
        }
        for apart in [(4.999_999, 5.0), (4.999, 5.0), (3_999.999, 4_000.0)] {
            assert!(!reads_alike(apart.0, apart.1), "{apart:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
