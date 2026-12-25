
    use super::*;

    /// Whether every strip [c, b, a] is strictly positive at `t`, exactly.
    fn retained_at(polynomials: &[[Scalar; 3]], t: f64) -> bool {
        polynomials.iter().all(|[c, b, a]| {
            let strip = Strip { c, b, a };
            strip.sign_at(t).unwrap() > 0
        })
    }

    /// #15984: strips whose coefficients carry components 200 orders below the rest, as the
    /// feet of parallel chamfer bands do, were ordered by squaring twice, which took those
    /// components below the least exact product ("outside exact arithmetic range"). Each root
    /// is placed on the binary64 lattice by the strips' own signs, and two roots in different
    /// lattice steps need nothing more. t^2 - t + 3/16 excludes about [1/4, 3/4] and
    /// t^2 - 3/5 t + 2/25 about [1/5, 2/5], so (0, 1/5) is the lowest retained run. Their tails
    /// differ, so they do not cancel in the comparison of the two lower roots.
    #[test]
    fn strips_with_far_apart_components_are_ordered_on_the_lattice() {
        let tail = 1e-200;
        let polynomials = [
            [vec![tail, 0.1875], vec![-1.0], vec![1.0]],
            [vec![3.0 * tail, 0.08], vec![-0.6], vec![1.0]],
        ];
        let t = retained_parameter(&polynomials).unwrap().unwrap();
        assert!(t > 0.0 && t < 0.2, "{t}");
        assert!(retained_at(&polynomials, t), "{t}");
    }

    /// A strip whose upper root is exactly 0 (t^2, or the line 7 t) excludes only t = 0, which
    /// is never retained: the rest of (0, 1) stays, with no search towards 0. (t - 1/4)(t - 3/4)
    /// leaves (0, 1/4) as the lowest run, whose lattice midpoint is about 1/8.
    #[test]
    fn a_root_exactly_at_zero_excludes_nothing_inside() {
        let middle = [vec![0.1875], vec![-1.0], vec![1.0]];
        for at_zero in [[vec![], vec![], vec![1.0]], [vec![], vec![7.0], vec![]]] {
            let polynomials = [at_zero, middle.clone()];
            let t = retained_parameter(&polynomials).unwrap().unwrap();
            assert!((t - 0.125).abs() < 1e-15, "{t}");
            assert!(retained_at(&polynomials, t), "{t}");
        }
    }

    /// Two lines that meet at 1/3, between two binary64 parameters, exclude t <= 1/3 and
    /// t >= 1/3: nothing is retained. Both roots fall in the same lattice step, where their
    /// exact values decide that they are equal.
    #[test]
    fn two_strips_meeting_between_binary64_parameters_retain_nothing() {
        let polynomials = [
            [vec![-1.0], vec![3.0], vec![]],
            [vec![1.0], vec![-3.0], vec![]],
        ];
        assert_eq!(retained_parameter(&polynomials).unwrap(), None);
    }

    /// A root's place: at a binary64, strictly between two neighbours, or outside [0, 1].
    #[test]
    fn roots_are_placed_on_the_binary64_lattice() {
        let (c, b, a) = (vec![-1.0], vec![3.0], Vec::new());
        let third = Root::of(
            &Strip {
                c: &c,
                b: &b,
                a: &a,
            },
            Which::Line,
            &[],
        )
        .unwrap();
        assert_eq!(third.place, Place::After((1.0_f64 / 3.0).to_bits()));
        let (c, b) = (vec![-0.5], vec![1.0]);
        let half = Root::of(
            &Strip {
                c: &c,
                b: &b,
                a: &a,
            },
            Which::Line,
            &[],
        )
        .unwrap();
        assert_eq!(half.place, Place::At(0.5_f64.to_bits()));
        // (t + 1)(t - 2) has its roots outside [0, 1].
        let (c, b, a) = (vec![-2.0], vec![-1.0], vec![1.0]);
        let strip = Strip {
            c: &c,
            b: &b,
            a: &a,
        };
        let disc = vec![9.0];
        assert_eq!(
            Root::of(&strip, Which::Lower, &disc).unwrap().place,
            Place::Below
        );
        assert_eq!(
            Root::of(&strip, Which::Upper, &disc).unwrap().place,
            Place::Above
        );
        assert_eq!(third.compare(&half).unwrap(), Ordering::Less);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
