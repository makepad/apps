
    use super::*;

    fn line(a: [f64; 2], b: [f64; 2]) -> Seg2 {
        Seg2::Line {
            a: Vec2::new(a[0], a[1]),
            b: Vec2::new(b[0], b[1]),
        }
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        a.dist(b) < 1e-12
    }

    /// From (5, 0) along +x: the segment under it, the two it meets end to end (one 0.005 short of
    /// touching, within `ALONG_MM`), and one drawn backwards, chain into -4 to 30, whatever order
    /// they come in. One 10 past the chain's end, one 0.5 off the line and running beside it, one
    /// across it, a slanted one through the point and an arc are not in line.
    #[test]
    fn in_line_reach_chains_touching_collinear_strokes_and_ignores_parallel_offset_ones() {
        let arc = Seg2::Arc {
            center: Vec2::new(5.0, 3.0),
            radius: 3.0,
            start: 0.0,
            sweep: 3.0,
        };
        let lines = [
            line([25.005, 0.0], [30.0, 0.0]),
            line([10.0, 0.0], [25.0, 0.0]),
            line([40.0, 0.0], [50.0, 0.0]),
            line([-5.0, 0.5], [60.0, 0.5]),
            line([5.0, -3.0], [5.0, 3.0]),
            line([0.0, -1.0], [10.0, 1.0]),
            arc,
            line([0.0, 0.0], [10.0, 0.0]),
            line([0.0, 0.0], [-4.0, 0.0]),
        ];
        let (p, u) = (Vec2::new(5.0, 0.0), Vec2::new(1.0, 0.0));
        let (behind, ahead) = in_line_reach(p, u, &lines.iter()).unwrap();
        assert!(
            close(behind, Vec2::new(-4.0, 0.0)) && close(ahead, Vec2::new(30.0, 0.0)),
            "{behind:?} {ahead:?}"
        );
        // Against the ray, the same span with its ends the other way round.
        let (behind, ahead) = in_line_reach(p, -u, &lines.iter()).unwrap();
        assert!(
            close(behind, Vec2::new(30.0, 0.0)) && close(ahead, Vec2::new(-4.0, 0.0)),
            "{behind:?} {ahead:?}"
        );
        // A point on a segment's end is held by it; a point 5 past the chain's end is held by none.
        let (_, ahead) = in_line_reach(Vec2::new(40.0, 0.0), u, &lines.iter()).unwrap();
        assert!(close(ahead, Vec2::new(50.0, 0.0)), "{ahead:?}");
        assert_eq!(in_line_reach(Vec2::new(35.0, 0.0), u, &lines.iter()), None);
        // 0.02 off the line, every segment is off it too.
        assert_eq!(in_line_reach(Vec2::new(5.0, 0.02), u, &lines.iter()), None);
        assert_eq!(in_line_reach(p, u, &std::iter::empty::<&Seg2>()), None);
    }

    /// The work an extension line costs, counted, not timed: the segments read. One pass reads every
    /// line of the view, so a lone edge in line costs two passes (one finds it, one finds nothing
    /// more) and a point on no edge one. A chain of `k` links met farthest first, the worst order,
    /// costs `k + 1`, and no chain more than [`MOST_PASSES`]: 200 strokes off the line stand for the
    /// rest of a busy view.
    #[test]
    fn in_line_reach_reads_each_line_once_a_pass() {
        let reads = std::cell::Cell::new(0_usize);
        let off_line = (0..200).map(|i| line([0.0, 1.0 + f64::from(i)], [5.0, 1.0 + f64::from(i)]));
        let view = |chain: Vec<Seg2>| {
            chain
                .into_iter()
                .chain(off_line.clone())
                .collect::<Vec<_>>()
        };
        let count = |p: Vec2, lines: &[Seg2]| {
            reads.set(0);
            let counted = lines.iter().inspect(|_| reads.set(reads.get() + 1));
            let found = in_line_reach(p, Vec2::new(1.0, 0.0), &counted);
            (found.map(|(_, ahead)| ahead.x), reads.get() / lines.len())
        };
        // Link `i` runs from x = i to x = i + 1 on y = 0; listed farthest first.
        let chain = |k: u32| {
            (0..k)
                .rev()
                .map(|i| line([f64::from(i), 0.0], [f64::from(i) + 1.0, 0.0]))
                .collect::<Vec<_>>()
        };
        let at = Vec2::new(0.5, 0.0);
        assert_eq!(
            count(at, &view(chain(1))),
            (Some(1.0), 2),
            "a lone edge: two passes"
        );
        assert_eq!(
            count(Vec2::new(0.5, 0.5), &view(chain(1))),
            (None, 1),
            "on no edge: one pass"
        );
        assert_eq!(
            count(at, &view(chain(4))),
            (Some(4.0), 5),
            "four links met farthest first"
        );
        let most = u32::try_from(MOST_PASSES).unwrap();
        assert_eq!(
            count(at, &view(chain(100))),
            (Some(f64::from(most)), MOST_PASSES),
            "capped"
        );
    }

    /// The segment's ends from the point along the ray, in its own order, only for a straight
    /// segment along the ray's line: parallel within 1e-9 and each end within `ALONG_MM` of it.
    #[test]
    fn along_line_gives_a_segments_ends_on_the_rays_line_only() {
        let (p, u) = (Vec2::new(1.0, 2.0), Vec2::new(0.0, 1.0));
        assert_eq!(
            along_line(p, u, &line([1.0, 5.0], [1.0, 3.0])),
            Some((3.0, 1.0))
        );
        assert_eq!(
            along_line(p, u, &line([1.009, 5.0], [1.009, 3.0])).map(|(a, _)| a),
            Some(3.0)
        );
        assert_eq!(along_line(p, u, &line([1.02, 5.0], [1.02, 3.0])), None);
        assert_eq!(
            along_line(p, u, &line([1.0, 5.0], [1.0, 5.0])),
            None,
            "no length, no direction"
        );
        assert_eq!(
            along_line(p, u, &line([0.0, 2.0], [3.0, 2.0])),
            None,
            "across the ray"
        );
    }

    /// Hostile numbers find nothing and never panic: a point or a direction that is not finite,
    /// segments with ends that are not finite or are huge, and a zero direction.
    #[test]
    fn in_line_reach_survives_hostile_numbers() {
        let bad = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            -f64::MAX,
            0.0,
            1e300,
        ];
        let mut lines = vec![line([0.0, 0.0], [10.0, 0.0])];
        for &x in &bad {
            for &y in &bad {
                lines.push(line([x, y], [y, x]));
                lines.push(line([0.0, 0.0], [x, y]));
            }
        }
        for &x in &bad {
            for &y in &bad {
                for u in [Vec2::new(1.0, 0.0), Vec2::new(x, y), Vec2::ZERO] {
                    let _ = in_line_reach(Vec2::new(x, y), u, &lines.iter());
                }
            }
        }
        // A finite point on the finite segment still finds it among them.
        let (behind, ahead) =
            in_line_reach(Vec2::new(2.0, 0.0), Vec2::new(1.0, 0.0), &lines.iter()).unwrap();
        assert!(behind.x <= 0.0 && ahead.x >= 10.0, "{behind:?} {ahead:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
