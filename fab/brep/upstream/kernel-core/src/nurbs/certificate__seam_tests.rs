
    use super::*;

    fn seg(uv0: (f64, f64), uv1: (f64, f64)) -> Segment {
        Segment {
            uv0: Point2::new(uv0.0, uv0.1),
            t0: 0.0,
            uv1: Point2::new(uv1.0, uv1.1),
            t1: 1.0,
            depth: 0,
        }
    }

    /// Each part as `((u0, v0), t0, (u1, v1), t1)`.
    fn parts(s: Segment, seams: &[Option<[f64; 2]>; 2]) -> Option<Vec<[f64; 6]>> {
        across_seam(s, seams).map(|ps| {
            ps.iter()
                .map(|p| [p.uv0.x, p.uv0.y, p.t0, p.uv1.x, p.uv1.y, p.t1])
                .collect()
        })
    }

    const V_CLOSED: [Option<[f64; 2]>; 2] = [None, Some([0.0, 1.0])];

    #[test]
    fn nodes_on_either_side_of_the_seam_go_the_short_way_across_it() {
        // v 0.125 to 0.875: an eighth to the seam at v = 0, an eighth on from v = 1, so the
        // seam is reached halfway, at u and t halfway too
        assert_eq!(
            parts(seg((0.25, 0.125), (0.75, 0.875)), &V_CLOSED),
            Some(vec![
                [0.25, 0.125, 0.0, 0.5, 0.0, 0.5],
                [0.5, 1.0, 0.5, 0.75, 0.875, 1.0]
            ])
        );
        // the other way round crosses from v = 1 to v = 0
        assert_eq!(
            parts(seg((0.25, 0.875), (0.75, 0.125)), &V_CLOSED),
            Some(vec![
                [0.25, 0.875, 0.0, 0.5, 1.0, 0.5],
                [0.5, 0.0, 0.5, 0.75, 0.125, 1.0]
            ])
        );
    }

    #[test]
    fn a_node_on_the_seam_starts_from_its_other_side() {
        // v = 0 is v = 1 across the seam: the whole piece runs from v = 1 to 0.875
        assert_eq!(
            parts(seg((0.25, 0.0), (0.75, 0.875)), &V_CLOSED),
            Some(vec![[0.25, 1.0, 0.0, 0.75, 0.875, 1.0]])
        );
    }

    #[test]
    fn nodes_within_half_the_domain_or_off_it_cross_nothing() {
        assert!(parts(seg((0.25, 0.125), (0.75, 0.625)), &V_CLOSED).is_none());
        // the same nodes on a surface that does not close in v, or closes in u only
        assert!(parts(seg((0.25, 0.125), (0.75, 0.875)), &[None, None]).is_none());
        assert!(parts(seg((0.25, 0.125), (0.75, 0.875)), &[Some([0.0, 1.0]), None]).is_none());
        // a node off the domain or not finite is left to the checks after
        for bad in [1.5, -0.5, f64::NAN, f64::INFINITY] {
            assert!(parts(seg((0.25, 0.125), (0.75, bad)), &V_CLOSED).is_none());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
