
    use super::*;
    use crate::error::SM_ERR;

    fn cause(r: Result<impl core::fmt::Debug>, want: TopologyFailure, status: i32) {
        let e = r.unwrap_err();
        assert_eq!(e.topology_failure(), Some(&want));
        assert_eq!(e.upstream_status(), Some(status));
    }

    fn loops(counts: &[usize]) -> CurveLoops {
        let n: usize = counts.iter().sum();
        let keys: Vec<CurveKey> = (0..n).map(CurveKey).collect();
        CurveLoops::from_loops(counts, None, Some(&keys), &vec![OrientType::Same; n])
    }

    #[test]
    fn start_index_and_start_end() {
        let l = loops(&[3, 4]);
        assert_eq!(l.loop_start_index(1).unwrap(), 3);
        cause(
            l.loop_start_index(2),
            TopologyFailure::LoopIndexOutOfRange { index: 2, loops: 2 },
            SM_ERR_INVALID_INPUT,
        );
        assert_eq!(l.loop_start_end(1).unwrap(), (0, 2));
        // the second loop holds curves 3..=6 (upstream started it at 2, WR-96)
        assert_eq!(l.loop_start_end(4).unwrap(), (3, 6));
        cause(
            l.loop_start_end(7),
            TopologyFailure::CurveIndexOutOfRange { index: 7 },
            SM_ERR,
        );
    }

    #[test]
    fn entering_and_leaving() {
        let l = loops(&[4]);
        assert_eq!(l.find_entering_and_leaving(1, 2).unwrap(), (1, 2));
        assert_eq!(l.find_entering_and_leaving(2, 1).unwrap(), (1, 2));
        assert_eq!(l.find_entering_and_leaving(0, 3).unwrap(), (3, 0));
        cause(
            l.find_entering_and_leaving(0, 2),
            TopologyFailure::CurvesNotAdjacent,
            SM_ERR,
        );
        cause(
            loops(&[2, 2]).find_entering_and_leaving(0, 3),
            TopologyFailure::CurvesNotInOneLoop,
            SM_ERR,
        );
        cause(
            CurveLoops::new().find_entering_and_leaving(0, 1),
            TopologyFailure::NoLoops,
            SM_ERR,
        );
    }

    #[test]
    fn append_and_insert() {
        let a = loops(&[2, 3]);
        let mut b = CurveLoops::new();
        b.append_loop(&a, 1).unwrap();
        assert_eq!(b.loop_counts, vec![3]);
        assert_eq!(b.curves, vec![CurveKey(2), CurveKey(3), CurveKey(4)]);
        b.insert_into_loops(CurveKey(9), CurveKey(3)).unwrap();
        assert_eq!(
            b.curves,
            vec![CurveKey(2), CurveKey(3), CurveKey(9), CurveKey(4)]
        );
        assert_eq!(b.loop_counts, vec![4]);
        cause(
            b.insert_into_loops(CurveKey(9), CurveKey(7)),
            TopologyFailure::CurveNotInLoops,
            SM_ERR_INVALID_INPUT,
        );
        cause(
            b.append_loop(&a, 2),
            TopologyFailure::LoopIndexOutOfRange { index: 2, loops: 2 },
            SM_ERR_INVALID_INPUT,
        );
    }

    #[test]
    fn segment_indices() {
        let mut s = IsoXSectSegment::new(CurveKey(0));
        assert_eq!(s.min_index(), NO_INDEX);
        s.start_enter = 2;
        s.start_leave = 3;
        s.end_enter = 5;
        s.end_leave = 6;
        assert_eq!(s.min_index(), 2);
        assert_eq!(s.max_index(), 6);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
