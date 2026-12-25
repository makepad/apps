
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn off(i: usize) -> Mismatch {
        Mismatch {
            record: Record::Face(index(i)),
            problem: Problem::Unevaluable(format!("item {i}")),
        }
    }

    /// The check's stages take their items a round at a time: past the first mismatch at most
    /// the rest of its round is worked out, not every item of the stage, and the mismatch and
    /// the answers kept before it are those of the items in order, as one after another.
    #[test]
    fn a_mismatch_ends_its_stage_within_one_round() {
        let kernel = crate::Kernel::default();
        let n = 10_000;
        for beside in [false, true] {
            let worked = AtomicUsize::new(0);
            let mut kept = Vec::new();
            let first = in_rounds(
                &kernel,
                n,
                beside,
                |_, i| {
                    worked.fetch_add(1, Ordering::Relaxed);
                    if i == 3 || i == 7 {
                        Err(off(i))
                    } else {
                        Ok(i)
                    }
                },
                |i| kept.push(i),
            );
            assert_eq!(first, Err(off(3)), "beside: {beside}");
            assert_eq!(kept, [0, 1, 2], "beside: {beside}");
            let round = crate::beside::one_round() * 4;
            let worked = worked.load(Ordering::Relaxed);
            assert!(
                worked <= round.max(4),
                "beside: {beside}: {worked} items worked out for a mismatch at the 4th"
            );
        }
        // Without a mismatch every item is kept, in order.
        for beside in [false, true] {
            let mut kept = Vec::new();
            in_rounds(&kernel, 1000, beside, |_, i| Ok(i), |i| kept.push(i)).unwrap();
            assert!(kept.iter().copied().eq(0..1000), "beside: {beside}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
