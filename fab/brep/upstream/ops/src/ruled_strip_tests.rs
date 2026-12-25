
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

    fn folds(e: &Fail) -> Refused {
        match e {
            Fail::Fold => Refused::TooLong { largest: None },
            Fail::Other => Refused::Other,
        }
    }

    /// A strip refused from `past` long on, naming `past` as the longest that builds (a pole, a
    /// turn), and a target `target` out along it.
    fn named(past: f64, target: f64) -> impl FnMut(f64) -> Result<Option<f64>, Option<f64>> {
        move |l| {
            if l > past {
                Err(Some(past))
            } else {
                Ok((l >= target).then_some(target))
            }
        }
    }

    #[allow(
        clippy::ref_option,
        reason = "the classifier's signature: `Fn(&E)` with `E` the refusal, here `Option<f64>`"
    )]
    fn too_long(e: &Option<f64>) -> Refused {
        Refused::TooLong { largest: *e }
    }

    /// `attempt`, counting its calls in `count`.
    fn counted<'a, E: 'a, A: FnMut(f64) -> Result<Option<f64>, E> + 'a>(
        count: &'a std::cell::Cell<usize>,
        mut attempt: A,
    ) -> impl FnMut(f64) -> Result<Option<f64>, E> + 'a {
        move |l| {
            count.set(count.get() + 1);
            attempt(l)
        }
    }

    /// The cylinder strip's arc leaning 60° in folds 10 / sin 60° = 11.547 out. From 2000 long,
    /// halved to 7.8125 (2000 / 2⁸), it reaches a target 4 out; a target 10 out (past 7.8125,
    /// short of the fold) is found by bisection toward 15.625; one 14 out (past the fold) is a
    /// fold. A strip that never folds and never reaches: missed. Always folding: a fold.
    #[test]
    fn a_target_short_of_the_fold_is_reached_and_one_past_it_folds() {
        let fold = 11.547_005_383_792_516; // 10 / sin 60° = 20 / sqrt 3 (ops computes no geometry: no sin here)
        assert_eq!(
            up_to_target(2000.0, 2000.0, strip(fold, 4.0), folds),
            Ok(Reach::Cut(4.0))
        );
        assert_eq!(
            up_to_target(2000.0, 2000.0, strip(fold, 10.0), folds),
            Ok(Reach::Cut(10.0))
        );
        assert_eq!(
            up_to_target(2000.0, 2000.0, strip(fold, 14.0), folds),
            Ok(Reach::Folded)
        );
        assert_eq!(
            up_to_target(2000.0, 2000.0, strip(f64::INFINITY, 5000.0), folds),
            Ok(Reach::Missed)
        );
        assert_eq!(
            up_to_target(2000.0, 2000.0, strip(0.0, 1.0), folds),
            Ok(Reach::<f64>::Folded)
        );
    }

    #[test]
    fn an_error_that_is_not_a_fold_is_passed_on() {
        let failing = |_: f64| -> Result<Option<f64>, Fail> { Err(Fail::Other) };
        assert_eq!(up_to_target(10.0, 10.0, failing, folds), Err(Fail::Other));
        // so too from a first length short of the longest
        let failing = |_: f64| -> Result<Option<f64>, Fail> { Err(Fail::Other) };
        assert_eq!(up_to_target(1.0, 10.0, failing, folds), Err(Fail::Other));
    }

    /// From 1 long the target 10 out is reached by doubling: 1, 2, 4, 8 miss, 16 cuts (5 tries).
    /// One past the longest, 2000, is missed after 1, 2, …, 1024 and 2000 (12 tries), never
    /// built longer. A first length past the longest, or not positive, starts at the longest.
    #[test]
    fn a_target_past_the_first_length_is_reached_by_lengthening() {
        let n = std::cell::Cell::new(0);
        let got = up_to_target(1.0, 2000.0, counted(&n, strip(f64::INFINITY, 10.0)), folds);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(10.0)), 5));
        let n = std::cell::Cell::new(0);
        let longest = std::cell::Cell::new(0.0_f64);
        let got = up_to_target(
            1.0,
            2000.0,
            counted(&n, |l| {
                longest.set(longest.get().max(l));
                strip(f64::INFINITY, 5000.0)(l)
            }),
            folds,
        );
        assert_eq!(
            (got, n.get(), longest.get()),
            (Ok(Reach::Missed), 12, 2000.0)
        );
        for first in [5000.0, 0.0, -1.0, f64::NAN] {
            let n = std::cell::Cell::new(0);
            let got = up_to_target(
                first,
                2000.0,
                counted(&n, strip(f64::INFINITY, 10.0)),
                folds,
            );
            assert_eq!((got, n.get()), (Ok(Reach::Cut(10.0)), 1), "{first}");
        }
    }

    /// Lengthened past the fold at 11.547 (naming no length): 1, 2, 4, 8 miss, 16 folds, and
    /// the target 10 out is found by bisection between 8 and 16 (12 folds, 10 cuts); one 14 out
    /// is past the fold: folded.
    #[test]
    fn a_target_lengthened_past_a_fold_is_found_between() {
        let fold = 11.547_005_383_792_516;
        let n = std::cell::Cell::new(0);
        let got = up_to_target(1.0, 2000.0, counted(&n, strip(fold, 10.0)), folds);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(10.0)), 7));
        assert_eq!(
            up_to_target(1.0, 2000.0, strip(fold, 14.0), folds),
            Ok(Reach::Folded)
        );
    }

    /// A strip refused past 11.5 that names 11.5 (a pole's arc, a turn): from 2000 the target 10
    /// out is cut at the length named (2 tries, no halving); one 14 out, missed at the length
    /// named, is bisected for between 11.5 and 2000, every length refused, and is past what
    /// builds (2 + 24 tries). From 1 long, lengthened to 16 and refused, the length named is
    /// tried before any bisection (6 tries). A named length past the strip refused, or short of
    /// one missed, is not tried: the search halves or bisects as for a fold.
    #[test]
    fn a_length_the_kernel_names_is_tried_once() {
        let n = std::cell::Cell::new(0);
        let got = up_to_target(2000.0, 2000.0, counted(&n, named(11.5, 10.0)), too_long);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(10.0)), 2));
        let n = std::cell::Cell::new(0);
        let got = up_to_target(2000.0, 2000.0, counted(&n, named(11.5, 14.0)), too_long);
        assert_eq!((got, n.get()), (Ok(Reach::Folded), 2 + FOLD_BISECTIONS));
        let n = std::cell::Cell::new(0);
        let got = up_to_target(1.0, 2000.0, counted(&n, named(11.5, 10.0)), too_long);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(10.0)), 6));
        // a strip that names a length past itself (3000) is halved from 2000, as a fold is
        let past = |l: f64| -> Result<Option<f64>, Option<f64>> {
            if l > 11.5 {
                Err(Some(3000.0))
            } else {
                Ok((l >= 10.0).then_some(10.0))
            }
        };
        assert_eq!(
            up_to_target(2000.0, 2000.0, past, too_long),
            Ok(Reach::Cut(10.0))
        );
    }

    /// The length the kernel names is one that builds, not always the longest (one found by
    /// halving): a strip refused past 13 that names 11.5 reaches a target 12 out, past the length
    /// named, by bisection between 11.5 (missed) and the length refused: from 2000, 2000 and 11.5
    /// then 1005.75, 508.625, ... 13.4419, 12.4709 (13 tries); from 1, lengthened 1 ... 16 then
    /// 11.5, 13.75, 12.625 (8 tries).
    #[test]
    fn a_target_past_the_length_the_kernel_names_is_bisected_for() {
        let under = |l: f64| -> Result<Option<f64>, Option<f64>> {
            if l > 13.0 {
                Err(Some(11.5))
            } else {
                Ok((l >= 12.0).then_some(12.0))
            }
        };
        let n = std::cell::Cell::new(0);
        let got = up_to_target(2000.0, 2000.0, counted(&n, under), too_long);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(12.0)), 13));
        let n = std::cell::Cell::new(0);
        let got = up_to_target(1.0, 2000.0, counted(&n, under), too_long);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(12.0)), 8));
    }

    /// A strip that fails to build at the length the kernel names (refused past 11.5, naming
    /// 11.5, and failing at 11.5 itself: a sheet closing on itself at a full turn) is nearly too
    /// long, as one failing in a bisection is: the target 11 out is bisected for below it. From 1:
    /// 1, 2, 4, 8, 16, 11.5, then 9.75, 10.625, 11.0625 (9 tries); from 2000: 2000, 11.5, halved
    /// to 5.75, then 8.625, 10.0625, 10.78125, 11.140625 (7 tries). Any other failure, at a
    /// length the kernel did not name, is the answer (1 try).
    #[test]
    fn a_failure_at_the_length_the_kernel_names_is_taken_as_too_long() {
        // Err(Some(named)): too long; Err(None): any other failure
        let edge = |l: f64| -> Result<Option<f64>, Option<f64>> {
            if l > 11.5 {
                Err(Some(11.5))
            } else if l == 11.5 {
                Err(None)
            } else {
                Ok((l >= 11.0).then_some(11.0))
            }
        };
        let classify = |e: &Option<f64>| match e {
            Some(l) => Refused::TooLong { largest: Some(*l) },
            None => Refused::Other,
        };
        let n = std::cell::Cell::new(0);
        let got = up_to_target(1.0, 2000.0, counted(&n, edge), classify);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(11.0)), 9));
        let n = std::cell::Cell::new(0);
        let got = up_to_target(2000.0, 2000.0, counted(&n, edge), classify);
        assert_eq!((got, n.get()), (Ok(Reach::Cut(11.0)), 7));
        let n = std::cell::Cell::new(0);
        let other = |_: f64| -> Result<Option<f64>, Option<f64>> { Err(None) };
        let got = up_to_target(1.0, 2000.0, counted(&n, other), classify);
        assert_eq!((got, n.get()), (Err(None), 1));
    }

    /// A longest length that is not a positive finite length builds nothing: the target is
    /// missed, and no strip is tried (a NaN would otherwise double for ever).
    #[test]
    fn no_strip_is_tried_without_a_longest_length() {
        for longest in [f64::NAN, 0.0, -1.0, f64::INFINITY] {
            let n = std::cell::Cell::new(0);
            let got = up_to_target(1.0, longest, counted(&n, named(11.5, 10.0)), too_long);
            assert_eq!((got, n.get()), (Ok(Reach::Missed), 0), "{longest}");
        }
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
