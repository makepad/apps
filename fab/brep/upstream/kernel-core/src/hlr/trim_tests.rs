
    use super::{index, straighten, Exact, Runs};
    use crate::hlr::curve::C3;
    use crate::math::Vec3;

    /// Only a circle is measured as one: an ellipse keeps its chords however round it is, and so
    /// does an arc whose frame is off unit by more than rounding.
    #[test]
    fn only_a_circle_is_kept_as_itself() {
        let arc = |r: [f64; 2], x: Vec3| C3::Arc {
            o: Vec3::new(0., 0., 0.),
            x,
            y: Vec3::new(0., 1., 0.),
            r,
            range: [1.5, 1.5 + 1e-6],
        };
        let breaks = [1.5, 1.5 + 1e-6];
        let unit_x = Vec3::new(1., 0., 0.);
        assert!(Exact::of(0, &arc([1e6, 1e6], unit_x), &breaks, 256, true).is_some());
        assert!(Exact::of(0, &arc([1e6, 1e6 + 5e-7], unit_x), &breaks, 256, true).is_none());
        let long_x = Vec3::new(1. + 1e-12, 0., 0.);
        assert!(Exact::of(0, &arc([1e6, 1e6], long_x), &breaks, 256, true).is_none());
    }

    /// A run straight in the chart is its two ends; a curved one, and one whose points each lie on
    /// the line through their neighbours but not on the run's one segment, keep every point.
    #[test]
    fn a_run_straight_in_the_chart_is_one_segment() {
        let run = |f: &dyn Fn(f64) -> [f64; 2]| -> Vec<([f64; 2], bool)> {
            (0..=256).map(|i| (f(i as f64 / 256.), false)).collect()
        };
        let mut pts = vec![([9., 9.], true)];
        pts.extend(run(&|t| [1. + 3. * t, 2. - 5. * t]));
        straighten(&mut pts, 1);
        assert_eq!(
            pts,
            [([9., 9.], true), ([1., 2.], false), ([4., -3.], false)]
        );
        let arc = run(&|t| [crate::math::det::cos(t), crate::math::det::sin(t)]);
        let mut pts = arc.clone();
        straighten(&mut pts, 0);
        assert_eq!(pts, arc);
        // Each turn is under rounding, but they add up across the run.
        let flat = run(&|t| [t, 1e-9 * t * t]);
        let mut pts = flat.clone();
        straighten(&mut pts, 0);
        assert_eq!(pts, flat);
    }

    /// Each segment as a run of its own.
    fn runs(segs: &[([f64; 2], [f64; 2])]) -> Runs<[f64; 2]> {
        let mut runs = Runs::new();
        for (a, b) in segs {
            runs.points.extend([*a, *b]);
            runs.close_run();
        }
        runs
    }

    #[test]
    fn horizontal_periodic_rims_keep_crossings_without_segment_copies() {
        let turn = std::f64::consts::TAU;
        let rims = [([0., 0.], [turn, 0.]), ([turn, 1.], [0., 1.])];
        let index = index(&runs(&rims), [Some(turn), None], [1., 0.5]).unwrap();
        assert!(index.entries.is_empty());
        assert!(index.starts.is_empty());
        assert_eq!(index.vcross, [0., 1.]);
    }

    /// A segment shifted across periods is named, not copied: each bucket lists the segment and
    /// its shift once, and only the non-horizontal ones. Two vertical seams one period apart,
    /// two horizontal rims, the inside point between: u is shifted by -2, -1, 0, 1 and 2 periods
    /// (`index`'s range for a boundary from 0 to one period, inside point at u = 1), so the ten
    /// shifted seams are the non-horizontal segments. Their mean span is the whole height, so
    /// the bucket count is its floor, the square root of ten rounded up: four buckets, each
    /// spanned by all ten, and no rim in any.
    #[test]
    fn shifted_segments_are_listed_by_name_once_per_bucket() {
        let turn = std::f64::consts::TAU;
        let segs = [
            ([0., 0.], [turn, 0.]),
            ([turn, 0.], [turn, 1.]),
            ([turn, 1.], [0., 1.]),
            ([0., 1.], [0., 0.]),
        ];
        let index = index(&runs(&segs), [Some(turn), None], [1., 0.5]).unwrap();
        assert_eq!(index.shifts.len(), 5);
        assert_eq!(index.starts, [0, 10, 20, 30, 40]);
        // The seams are the runs' segments at points 2 and 6.
        let expected: Vec<(usize, usize)> = [2, 6]
            .into_iter()
            .flat_map(|j| (0..5).map(move |s| (j, s)))
            .collect();
        for bucket in index.entries.chunks(10) {
            let mut named: Vec<(usize, usize)> =
                bucket.iter().map(|e| super::decode(*e).unwrap()).collect();
            named.sort_unstable();
            assert_eq!(named, expected);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
