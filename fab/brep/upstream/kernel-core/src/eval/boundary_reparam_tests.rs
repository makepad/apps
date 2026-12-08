
    use super::*;

    /// [`refine`] as it was: every piece tested again in every pass. Returns the pieces tested.
    #[allow(clippy::too_many_arguments)]
    fn refine_every_piece(
        edge: &NlCurve,
        iso: &NlCurve,
        samples: &[(f64, Vec3)],
        [first, last]: [f64; 2],
        [target, limit]: [f64; 2],
        increasing: bool,
        params: &mut Vec<f64>,
        values: &mut Vec<f64>,
    ) -> Option<usize> {
        let mut tested = 0;
        loop {
            let mut split: Vec<(usize, f64, f64)> = Vec::new();
            for i in 0..params.len().checked_sub(1)? {
                let (ta, tb) = (*params.get(i)?, *params.get(i + 1)?);
                let (ga, gb) = (*values.get(i)?, *values.get(i + 1)?);
                let tm = 0.5 * (ta + tb);
                if !(tm > ta && tm < tb) {
                    continue;
                }
                tested += 1;
                let mut off = false;
                let mut mid_s = None;
                for f in [0.5, 0.2113, 0.7887] {
                    let tf = ta + (tb - ta) * f;
                    let lin = ga + (gb - ga) * f;
                    let hint = if increasing {
                        samples.partition_point(|x| x.0 < lin)
                    } else {
                        samples.partition_point(|x| x.0 > lin)
                    }
                    .min(samples.len().saturating_sub(1));
                    let window = hint.saturating_sub(WINDOW)..(hint + WINDOW).min(samples.len());
                    let on_edge = point(edge, tf)?;
                    let (s, _) = nearest(iso, samples, window, on_edge)?;
                    let s = s.max(first).min(last);
                    if point(iso, s)?.dist(on_edge) > limit {
                        return None;
                    }
                    let speed = norm_up_of(derivs(iso, s)?[1])?;
                    if (s - lin).abs() * speed > target {
                        off = true;
                    }
                    if f == 0.5 {
                        mid_s = Some(s);
                    }
                }
                if off {
                    let s = mid_s?.max(ga.min(gb)).min(ga.max(gb));
                    split.push((i, tm, s));
                }
            }
            if split.is_empty() || params.len() + split.len() > MOST_PIECES {
                return Some(tested);
            }
            let (mut new_params, mut new_values) = (Vec::new(), Vec::new());
            let mut pending = split.into_iter().peekable();
            for (i, (t, g)) in params.iter().zip(values.iter()).enumerate() {
                new_params.push(*t);
                new_values.push(*g);
                if let Some((_, tm, s)) = pending.next_if(|(at, _, _)| *at == i) {
                    new_params.push(tm);
                    new_values.push(s);
                }
            }
            *params = new_params;
            *values = new_values;
        }
    }

    /// A straight edge of `length` mm on a boundary that runs at an uneven pace (control points
    /// at 0, 1/10, 9/10 and 1 of its length): the map of the edge's parameter onto the
    /// boundary's is far from linear, so it takes many pieces.
    fn uneven_boundary(length: f64) -> (NlCurve, NlCurve) {
        let iso = NlCurve::new(
            [0.0, 0.1, 0.9, 1.0]
                .map(|x| CPoint::new(x * length, 0.0, 0.0, NOW))
                .to_vec(),
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let edge = NlCurve::new(
            [0.0, 1.0]
                .map(|x| CPoint::new(x * length, 0.0, 0.0, NOW))
                .to_vec(),
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        (edge, iso)
    }

    #[test]
    fn a_piece_found_within_the_target_is_not_tested_again_and_the_map_is_the_same() {
        const CAP: f64 = 1e-3;
        for length in [10.0, 100.0, 1000.0] {
            let (edge, iso) = uneven_boundary(length);
            let spans = Spans::of(&iso).unwrap();
            let samples = spans.samples(&iso, false).unwrap();
            let first = first_map(&edge, &iso, false, [0.0, 1.0], CAP, &samples).unwrap();
            for target in [CAP / 10.0, CAP / 100.0] {
                let (mut params, mut values) = first.clone();
                let (mut was_params, mut was_values) = first.clone();
                let mut tested = 0;
                refine(
                    &edge,
                    &iso,
                    &samples,
                    [0.0, 1.0],
                    [target, MISS * CAP],
                    true,
                    &mut params,
                    &mut values,
                    &mut tested,
                )
                .unwrap();
                let was = refine_every_piece(
                    &edge,
                    &iso,
                    &samples,
                    [0.0, 1.0],
                    [target, MISS * CAP],
                    true,
                    &mut was_params,
                    &mut was_values,
                )
                .unwrap();
                assert_eq!(params, was_params, "length {length}, target {target}");
                assert_eq!(values, was_values, "length {length}, target {target}");
                // Each piece of the final map was tested at most once, and each piece that was
                // split too: the pieces of the map and the splits that made them.
                let made = 2 * params.len();
                assert!(tested <= made, "{tested} tested, {} pieces", params.len());
                eprintln!(
                    "length {length} target {target:e}: {} pieces, tested {tested}, was {was}",
                    params.len()
                );
            }
        }
    }

    #[test]
    fn a_boundary_knot_replaces_only_a_sample_within_knot_resolution() {
        let iso = NlCurve::new(
            [0.0, 0.5, 1.0]
                .map(|x| CPoint::new(x, 0.0, 0.0, NOW))
                .to_vec(),
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        )
        .unwrap();
        for (start, end) in [(0.0, 1.0), (1.0, 0.0)] {
            for offset in [-1e-8, -8.0 * f64::EPSILON, 8.0 * f64::EPSILON, 1e-8] {
                let mut params = vec![0.0, 0.5, 1.0];
                let mut values = vec![start, 0.5 + offset, end];
                cross_knots(&iso, start > end, &mut params, &mut values).unwrap();

                assert_eq!(params.len(), if offset.abs() < 1e-12 { 3 } else { 4 });
                assert_eq!(values.iter().filter(|&&v| v == 0.5).count(), 1);
                assert_eq!(params.first(), Some(&0.0));
                assert_eq!(params.last(), Some(&1.0));
                assert_eq!(values.first(), Some(&start));
                assert_eq!(values.last(), Some(&end));
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
