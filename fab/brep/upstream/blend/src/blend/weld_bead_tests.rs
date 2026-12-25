
    use super::{kept_with_gaps, overlap_in_part, turned_gap, Profile};

    /// A gap is told only between stretches that are kept: an end facing a stretch that is no
    /// joint is where the bead stops (`CodeRabbit` on #29090).
    #[test]
    fn a_gap_is_only_between_stretches_kept() {
        let flags = |keep: [bool; 3]| -> Vec<(usize, [bool; 2])> {
            kept_with_gaps(vec![0, 1, 2], |&i| Ok(keep[i])).unwrap()
        };
        assert_eq!(
            flags([true, true, true]),
            vec![(0, [false, true]), (1, [true, true]), (2, [true, false])]
        );
        // the last stretch is no joint: the middle one stops at its end, with no gap there
        assert_eq!(
            flags([true, true, false]),
            vec![(0, [false, true]), (1, [true, false])]
        );
        assert_eq!(flags([false, true, false]), vec![(1, [false, false])]);
    }
    use crate::blend::foot_blend::WELD_FIT_TOLERANCE;
    use crate::geom::vector3d::{Point3, Vec3};

    fn profile(points: &[Point3], weights: &[f64]) -> Profile {
        Profile {
            root: Point3::new(0.0, 0.0, 0.0),
            points: points.to_vec(),
            weights: weights.to_vec(),
        }
    }

    /// A square wrap: the floor `z = 0`, the first bead's floor foot along `x` turned a quarter
    /// about `z` lands on the second's along `y`, the wall foot over the root stays, and an
    /// arc's middle point turns with them: the gap is rounding only.
    #[test]
    fn a_profile_turned_onto_its_twin_meets_it() {
        let w = [1.0, 0.8, 1.0];
        let first = profile(
            &[
                Point3::new(5.0, 0.0, 0.0),
                Point3::new(3.0, 0.0, 3.0),
                Point3::new(0.0, 0.0, 5.0),
            ],
            &w,
        );
        let second = profile(
            &[
                Point3::new(0.0, 5.0, 0.0),
                Point3::new(0.0, 3.0, 3.0),
                Point3::new(0.0, 0.0, 5.0),
            ],
            &w,
        );
        let turned = first.turned(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            core::f64::consts::FRAC_PI_2,
        );
        let gap = turned_gap(&turned, &second);
        assert!(gap.is_some_and(|g| g < 1e-9), "{gap:?}");
        // the same points with other weights: the weights' spread over the reach
        let heavier = profile(&second.points, &[1.0, 0.9, 1.0]);
        let gap = turned_gap(&turned, &heavier).unwrap_or(f64::INFINITY);
        let want = (0.9 / 0.8 - 1.0) * 5.0;
        assert!(gap >= want && gap < want + 1e-9, "{gap} {want}");
    }

    /// The reviewer's case on #18495: wall legs 0.01, the turned wall foot 0.0099 off the axis
    /// and so only 0.00141 above the root, the receiving one on the axis at 0.01. The feet's
    /// offsets from the axis add to 0.0099, under the fit tolerance (0.01), but the feet are
    /// 0.0131 apart: refused by the gap.
    #[test]
    fn a_wall_foot_off_the_axis_and_low_is_caught_by_the_gap() {
        let low = (0.01_f64 * 0.01 - 0.0099 * 0.0099).sqrt();
        let turned = profile(
            &[Point3::new(0.01, 0.0, 0.0), Point3::new(-0.0099, 0.0, low)],
            &[],
        );
        let receiving = profile(
            &[Point3::new(0.01, 0.0, 0.0), Point3::new(0.0, 0.0, 0.01)],
            &[],
        );
        let gap = turned_gap(&turned, &receiving).unwrap_or(0.0);
        assert!(gap > WELD_FIT_TOLERANCE, "{gap}");
        assert!((gap - 0.0131).abs() < 1e-4, "{gap}");
    }

    /// Two joints on one line, each over its own stretch: one along 0..60 and one along 0..100
    /// share 0..60 and overlap in part in either order (#26408); 0..50 and 50..100 only touch,
    /// and 0..40 and 60..100 lie apart: neither overlaps.
    #[test]
    fn joints_on_one_line_overlap_in_part_only_where_they_share_a_stretch() {
        use crate::curve::curve::Curve;
        use crate::kernel::Kernel;
        use crate::primitive::api_curves::create_line_segment;
        let k = Kernel::default();
        let joint = |a: f64, b: f64| {
            let c = Curve::from(
                create_line_segment(Point3::new(45.0, a, 10.0), Point3::new(45.0, b, 10.0))
                    .unwrap(),
            );
            let i = c.natural_interval();
            let ends =
                [i.min(), i.evaluate(0.5), i.max()].map(|t| c.evaluate_point(&k, t).unwrap());
            (c, ends)
        };
        let overlap = |(c, x): &(Curve, [Point3; 3]), (d, y): &(Curve, [Point3; 3])| {
            overlap_in_part(&k, (c, *x), (d, *y), 1e-6).unwrap()
        };
        let (short, long) = (joint(0.0, 60.0), joint(0.0, 100.0));
        assert!(overlap(&short, &long) && overlap(&long, &short));
        let (first, second) = (joint(0.0, 50.0), joint(50.0, 100.0));
        assert!(!overlap(&first, &second) && !overlap(&second, &first));
        let (near, far) = (joint(0.0, 40.0), joint(60.0, 100.0));
        assert!(!overlap(&near, &far) && !overlap(&far, &near));
    }

    /// A sagitta refusal where no sagitta builds (a bound of 0, below or not a number) has no
    /// fit, and the readers that look on from it (`beads_apart`'s edges after it, the shaped
    /// ends of `ends_at_sagitta_fit`) read it as a sagitta of 0, as they read the fit of 0 it
    /// gave before. A leg below the body's resolution names no fit and does not say that no
    /// leg builds either.
    #[test]
    fn where_no_sagitta_builds_the_sagitta_read_on_is_0() {
        use super::{no_leg_below_resolution, sagitta_fit_of, sagitta_refusal, OP};
        use crate::error::blend::BlendFailure;
        use crate::error::{Bound, Failure, Fit, FitMeasure};
        let edge = crate::topology::EdgeId::from_index(2);
        for bound in [0.0, -1.0, f64::NAN] {
            let refused = sagitta_refusal(edge, bound);
            assert_eq!(refused.fit(), None, "{bound}");
            assert_eq!(refused.none_builds(), Some(FitMeasure::Sagitta), "{bound}");
            assert_eq!(sagitta_fit_of(&refused), Some(0.0), "{bound}");
        }
        let below = f64::from_bits(1.5f64.to_bits() - 1);
        assert_eq!(sagitta_fit_of(&sagitta_refusal(edge, 1.5)), Some(below));
        let no_leg = Failure::new(OP, BlendFailure::NoRoom(super::NoRoomReason::NoToeAtLeg))
            .with_fit(Fit::closed(0.0, FitMeasure::Leg, Bound::AtMost, None))
            .into_error();
        let kept = no_leg_below_resolution(1e-6, no_leg);
        assert_eq!((kept.fit(), kept.none_builds()), (None, None));
    }

    #[test]
    fn least_corner_point_treats_signed_zeros_as_equal_and_survives_nan() {
        let p = Point3::new(0.0, 0.0, 0.0);
        let q = Point3::new(-0.0, 0.001, 0.0);
        assert_eq!(super::least_corner_point([p, q]).unwrap().y, 0.0);
        assert_eq!(super::least_corner_point([q, p]).unwrap().y, 0.0);
        let nan = Point3::new(f64::NAN, 0.0, 0.0);
        assert_eq!(super::least_corner_point([nan, q, p]), Some(p));
        assert_eq!(super::least_corner_point([p, q, nan]), Some(p));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
