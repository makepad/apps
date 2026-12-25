
    use core::cell::Cell;

    use super::super::{Face, OP};
    use super::*;
    use crate::error::SolidError;

    /// A fill is made once for each input while fills are kept, its counts with it, and an input
    /// that differs in any one number, by the sign of a zero even, is another; outside, each is
    /// made.
    #[test]
    fn a_fill_is_made_once_for_each_input_while_kept() {
        let faces = [Face::default(), Face::default()];
        let mut moved = faces;
        moved[1].slope = -0.0;
        let jets = vec![vec![vec![[1.0, 2.0, 3.0, 1.0]]]];
        let mut bent = jets.clone();
        bent[0][0][0][2] = f64::from_bits(3.0_f64.to_bits() + 1);
        let one = CurvedInput {
            faces: &faces,
            above: &[true, false],
            jets: &jets,
            qs: &[3],
            round: &[0, 1],
            face: &[1, 0],
            rev: &[false, false],
            spring_lifts: &[0.0],
            tol: 1e-9,
            margin: false,
        };
        let others = [
            CurvedInput {
                faces: &moved,
                ..one
            },
            CurvedInput {
                above: &[true, true],
                ..one
            },
            CurvedInput { jets: &bent, ..one },
            CurvedInput { qs: &[4], ..one },
            CurvedInput {
                round: &[1, 0],
                ..one
            },
            CurvedInput {
                face: &[0, 1],
                ..one
            },
            CurvedInput {
                rev: &[false, true],
                ..one
            },
            CurvedInput {
                spring_lifts: &[-0.0],
                ..one
            },
            CurvedInput { tol: 2e-9, ..one },
            CurvedInput {
                margin: true,
                ..one
            },
        ];
        let made = Cell::new(0_usize);
        let ask = |input: &CurvedInput<'_>| {
            let mut stats = FillStats::default();
            let answer = kept_or(input, &mut stats, |stats| {
                made.set(made.get() + 1);
                stats.solves = made.get();
                Err(Refusal::invalid("no fill"))
            });
            assert_eq!(answer.unwrap_err(), Refusal::invalid("no fill"));
            stats.solves
        };
        assert_eq!((ask(&one), ask(&one)), (1, 2), "not kept outside");
        let kept = keep_curved_fills();
        assert_eq!((ask(&one), ask(&one)), (3, 3));
        for (i, other) in others.iter().enumerate() {
            assert_eq!((ask(other), ask(other)), (4 + i, 4 + i), "input {i}");
        }
        // an inner one leaves the outer one's fills
        drop(keep_curved_fills());
        assert_eq!(ask(&one), 3);
        drop(kept);
        assert_eq!(ask(&one), 14, "dropped with it");
    }

    /// An attempt told to stop says nothing about its input.
    #[test]
    fn a_stopped_fill_is_not_kept() {
        let input = CurvedInput {
            faces: &[],
            above: &[],
            jets: &[],
            qs: &[],
            round: &[],
            face: &[],
            rev: &[],
            spring_lifts: &[],
            tol: 1.0,
            margin: false,
        };
        let _kept = keep_curved_fills();
        let mut stats = FillStats::default();
        let stopped = kept_or(
            &input,
            &mut stats,
            |_| Err(SolidError::cancelled(OP).into()),
        );
        assert!(stopped.unwrap_err().error.is_cancelled());
        let made = kept_or(&input, &mut stats, |_| Ok(Fill::default()));
        assert!(made.is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
