
    use super::pieces_between;
    use crate::math::Point3;

    /// A rail along x from 0 to 10, its parameter its x.
    fn at(x: f64) -> (f64, Point3) {
        (x, Point3::new(x, 0.0, 0.0))
    }

    fn spans(pieces: &[crate::geom::extent1d::Extent1d]) -> Vec<(f64, f64)> {
        pieces.iter().map(|p| (p.min(), p.max())).collect()
    }

    /// A touch nearer the rail's end than the stitch keeps is not split at, so no sliver is
    /// left at the end (#35676); one near its start, or near the last split, neither.
    #[test]
    fn no_piece_is_shorter_than_the_stitch_keeps() {
        let ends = [at(0.0), at(10.0)];
        let one_point = 0.2;
        assert_eq!(
            spans(&pieces_between(ends, &[at(4.0), at(9.9)], one_point)),
            vec![(0.0, 4.0), (4.0, 10.0)]
        );
        assert_eq!(
            spans(&pieces_between(
                ends,
                &[at(0.1), at(4.0), at(4.15), at(7.0)],
                one_point
            )),
            vec![(0.0, 4.0), (4.0, 7.0), (7.0, 10.0)]
        );
        // a touch past the stitch's reach of the end still splits
        assert_eq!(
            spans(&pieces_between(ends, &[at(9.7)], one_point)),
            vec![(0.0, 9.7), (9.7, 10.0)]
        );
        // only touches at the ends: one piece, nothing to split
        assert_eq!(
            spans(&pieces_between(ends, &[at(9.95)], one_point)),
            vec![(0.0, 10.0)]
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
