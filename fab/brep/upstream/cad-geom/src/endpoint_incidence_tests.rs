
    use super::EndpointIncidence2;

    #[test]
    fn endpoint_incidence_preserves_tolerance_and_distinct_edge_degree() {
        use cad_values::Vec2;
        let p = |x, y| Vec2::new(x, y);
        let edge = |id, point| (id, [point, point]);
        // Negative and positive cells meet across zero. Coincidence is inclusive,
        // but not transitive: the third edge is near the second, not the query.
        let index = EndpointIncidence2::new(
            [
                edge(7, p(-0.5, 0.)),
                edge(8, p(0.5, 0.)),
                edge(9, p(1.5, 0.)),
            ],
            1.,
        );
        assert_eq!(index.degree_two(p(-0.5, 0.)), Some([7, 8]));
        assert_eq!(index.degree_two(p(0.5, 0.)), None); // Three distinct edges.
        assert_eq!(index.degree_two(p(10., 0.)), None); // No edges.
        assert_eq!(index.degree_two(p(-1.5, 0.)), None); // One edge, two ends.

        // Sharing a cell does not imply coincidence: its diagonal is longer than
        // the tolerance. Closed edges still count once at the query.
        let index = EndpointIncidence2::new(
            [
                edge(1, p(0., 0.)),
                edge(2, p(0.5, 0.)),
                edge(3, p(0.9, 0.9)),
            ],
            1.,
        );
        assert_eq!(index.degree_two(p(0., 0.)), Some([1, 2]));

        // Keep hypot semantics: squared distance would underflow to zero here.
        let index =
            EndpointIncidence2::new([edge(1, p(0., 0.)), edge(2, p(0.8e-200, 0.8e-200))], 1e-200);
        assert_eq!(index.degree_two(p(0., 0.)), None);
    }

    #[test]
    fn endpoint_incidence_matches_pairwise_distance_queries() {
        use cad_values::Vec2;
        // Distinct labelled edges with nearby endpoints.
        // Check the index against the original scan, including grid boundaries.
        let edges: Vec<_> = (0..1200)
            .map(|i| {
                let a = Vec2::new((i % 40) as f64 * 2. - 40., (i / 40) as f64 * 4. - 60.);
                (i, [a, Vec2::new(a.x + 0.75, a.y + 0.25)])
            })
            .collect();
        let index = EndpointIncidence2::new(edges.iter().copied(), 1.);
        for (_, endpoints) in &edges {
            for point in endpoints {
                for offset in [-1., -0.25, 0., 0.25, 1.] {
                    let point = Vec2::new(point.x + offset, point.y);
                    let expected: Vec<_> = edges
                        .iter()
                        .filter(|(_, ends)| {
                            ends.iter()
                                .any(|p| crate::det::hypot(p.x - point.x, p.y - point.y) <= 1.)
                        })
                        .map(|(id, _)| *id)
                        .collect();
                    let actual = index.degree_two(point).map(|mut ids| {
                        ids.sort_unstable();
                        ids
                    });
                    let expected = match expected.as_slice() {
                        &[a, b] => Some([a, b]),
                        _ => None,
                    };
                    assert_eq!(actual, expected);
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
