
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Fail {
        Fold,
        Other,
    }

    /// A strip that folds from `fold` long on, and a target `target` out along it: the cut is
    /// the target's distance.
    fn strip(fold: f64, target: f64) -> impl FnMut(f64) -> Result<Option<f64>, Fail> {
        move |l| {
            if l >= fold {
                Err(Fail::Fold)
            } else {
                Ok((l >= target).then_some(target))
            }
        }
    }

    fn folds(e: &Fail) -> bool {
        *e == Fail::Fold
    }

    /// The cylinder strip's arc leaning 60° in folds 10 / sin 60° = 11.547 out. From 2000 long,
    /// halved to 7.8125 (2000 / 2⁸), it reaches a target 4 out; a target 10 out (past 7.8125,
    /// short of the fold) is found by bisection toward 15.625; one 14 out (past the fold) is a
    /// fold. A strip that never folds and never reaches: missed. Always folding: a fold.
    #[test]
    fn a_target_short_of_the_fold_is_reached_and_one_past_it_folds() {
        let fold = 11.547_005_383_792_516; // 10 / sin 60° = 20 / sqrt 3 (ops computes no geometry: no sin here)
        assert_eq!(
            up_to_target(2000.0, strip(fold, 4.0), folds),
            Ok(Reach::Cut(4.0))
        );
        assert_eq!(
            up_to_target(2000.0, strip(fold, 10.0), folds),
            Ok(Reach::Cut(10.0))
        );
        assert_eq!(
            up_to_target(2000.0, strip(fold, 14.0), folds),
            Ok(Reach::Folded)
        );
        assert_eq!(
            up_to_target(2000.0, strip(f64::INFINITY, 5000.0), folds),
            Ok(Reach::Missed)
        );
        assert_eq!(
            up_to_target(2000.0, strip(0.0, 1.0), folds),
            Ok(Reach::<f64>::Folded)
        );
    }

    #[test]
    fn an_error_that_is_not_a_fold_is_passed_on() {
        let failing = |_: f64| -> Result<Option<f64>, Fail> { Err(Fail::Other) };
        assert_eq!(up_to_target(10.0, failing, folds), Err(Fail::Other));
    }

    #[test]
    fn the_arrays_reach_the_kernel() {
        assert_eq!(ruling_angle(0.0), Some(std::f64::consts::FRAC_PI_2));
        assert!((far_tolerance(10.0, 5.0) - 1.5e-4).abs() < 1e-18);
        let x = [1.0, 0.0, 0.0];
        assert_eq!(strip_folds(|_| Some((x, [-1.0, 0.0, 0.0]))), Some(true));
        assert_eq!(strip_folds(|_| Some((x, x))), Some(false));
        assert_eq!(
            strays(1e-3, |f| Some(([f, 0.0, 0.0], [f, 0.0, 0.0]))),
            Some(false)
        );
        assert!(cut_away([0.0, 1.0, 0.0], x, 1e-9));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
