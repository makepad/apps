
    use super::*;

    fn spans(breaks: &[f64], edges: &[u32]) -> LoopSpans {
        LoopSpans {
            breaks: breaks.to_vec(),
            linear_breaks: Vec::new(),
            segments: edges
                .iter()
                .map(|&e| Segment::Edge(EdgeId::from_index(e)))
                .collect(),
        }
    }

    /// The map sending each of `from` to the matching `to`.
    fn map(from: &[f64], to: &[f64]) -> KnotMap {
        KnotMap(from.iter().copied().zip(to.iter().copied()).collect())
    }

    /// The identity map on `knots`.
    fn id(knots: &[f64]) -> KnotMap {
        KnotMap::identity(knots)
    }

    #[test]
    fn faces_take_the_curves_whose_spans_they_cover() {
        let knots = [0.0, 1.0, 2.0, 3.0];
        let edge_curves = vec![
            (EdgeId::from_index(7), 2),
            (EdgeId::from_index(8), 0),
            (EdgeId::from_index(9), 1),
        ];
        let s = spans(&knots, &[7, 8, 9]);
        let f = |i: u32| FaceId::from_index(i);
        // one face over the first two segments, one over the third
        let got = layer_sources(
            &edge_curves,
            &[&s],
            &[Some(id(&knots))],
            &knots,
            &[(f(0), 0.0, 2.0), (f(1), 2.0, 3.0)],
        )
        .unwrap();
        assert_eq!(got, vec![(f(0), vec![0, 2]), (f(1), vec![1])]);
    }

    /// Sections whose knots differ: each one's breaks go through its own map (here the
    /// second rescaled from [0, 3] to [0, 1] and given the first's middle knot), and each
    /// face takes the curves whose mapped spans it covers.
    #[test]
    fn sections_whose_knots_differ_go_through_their_maps() {
        let a = spans(&[0.0, 0.5, 1.0], &[1, 2]);
        let b = spans(&[0.0, 3.0], &[3]);
        let edge_curves = vec![
            (EdgeId::from_index(1), 0),
            (EdgeId::from_index(2), 1),
            (EdgeId::from_index(3), 2),
        ];
        let surface = [0.0, 0.5, 1.0];
        let f = |i: u32| FaceId::from_index(i);
        let got = layer_sources(
            &edge_curves,
            &[&a, &b],
            &[Some(id(&surface)), Some(map(&[0.0, 3.0], &[0.0, 1.0]))],
            &surface,
            &[(f(0), 0.0, 0.5), (f(1), 0.5, 1.0)],
        )
        .unwrap();
        assert_eq!(got, vec![(f(0), vec![0, 2]), (f(1), vec![1, 2])]);
    }

    /// An open profile's segments name their curves directly, and a gap line's span
    /// belongs to no curve: the face over it holds only the other section's curve.
    #[test]
    fn open_segments_name_their_curves_and_a_gap_line_none() {
        let knots = [0.0, 1.0, 2.0, 3.0];
        let open = LoopSpans {
            breaks: knots.to_vec(),
            linear_breaks: Vec::new(),
            segments: vec![Segment::Curve(1), Segment::GapLine, Segment::Curve(0)],
        };
        let other = LoopSpans {
            breaks: knots.to_vec(),
            linear_breaks: Vec::new(),
            segments: vec![Segment::Curve(2), Segment::Curve(3), Segment::Curve(4)],
        };
        let f = |i: u32| FaceId::from_index(i);
        let got = layer_sources(
            &[],
            &[&open, &other],
            &[Some(id(&knots)), Some(id(&knots))],
            &knots,
            &[(f(0), 0.0, 1.0), (f(1), 1.0, 2.0), (f(2), 2.0, 3.0)],
        )
        .unwrap();
        assert_eq!(
            got,
            vec![(f(0), vec![1, 2]), (f(1), vec![3]), (f(2), vec![0, 4])]
        );
    }

    #[test]
    fn a_curve_merged_to_one_knot_is_not_traced() {
        let s = spans(&[0.0, 0.5, 0.5004, 1.0], &[1, 2, 3]);
        let edge_curves = vec![
            (EdgeId::from_index(1), 0),
            (EdgeId::from_index(2), 1),
            (EdgeId::from_index(3), 2),
        ];
        let surface = [0.0, 0.5, 1.0];
        let got = layer_sources(
            &edge_curves,
            &[&s],
            &[Some(map(&[0.0, 0.5, 0.5004, 1.0], &[0.0, 0.5, 0.5, 1.0]))],
            &surface,
            &[],
        );
        assert_eq!(got, Err(NotTraced::SegmentMerged));
    }

    #[test]
    fn a_missing_or_broken_map_is_not_traced() {
        let knots = [0.0, 1.0, 2.0];
        let s = spans(&knots, &[1, 2]);
        let edge_curves = vec![(EdgeId::from_index(1), 0), (EdgeId::from_index(2), 1)];
        assert_eq!(
            layer_sources(&edge_curves, &[&s], &[None], &knots, &[]),
            Err(NotTraced::KnotMapBroken)
        );
        assert_eq!(
            layer_sources(&edge_curves, &[&s], &[], &knots, &[]),
            Err(NotTraced::KnotMapBroken)
        );
        // a break the map does not hold
        assert_eq!(
            layer_sources(
                &edge_curves,
                &[&s],
                &[Some(map(&[0.0, 2.0], &[0.0, 2.0]))],
                &knots,
                &[]
            ),
            Err(NotTraced::KnotMapBroken)
        );
    }

    #[test]
    fn a_face_bound_off_the_knots_is_not_traced() {
        let knots = [0.0, 1.0, 2.0];
        let s = spans(&knots, &[1, 2]);
        let edge_curves = vec![(EdgeId::from_index(1), 0), (EdgeId::from_index(2), 1)];
        let got = layer_sources(
            &edge_curves,
            &[&s],
            &[Some(id(&knots))],
            &knots,
            &[(FaceId::from_index(0), 0.0, 1.5)],
        );
        assert_eq!(got, Err(NotTraced::FaceOffKnots));
    }

    #[test]
    fn a_break_off_the_surface_s_knots_is_not_traced() {
        let knots = [0.0, 1.0, 2.0];
        let s = spans(&knots, &[1, 2]);
        let edge_curves = vec![(EdgeId::from_index(1), 0), (EdgeId::from_index(2), 1)];
        // the surface's knots lack the sections' middle knot
        let got = layer_sources(&edge_curves, &[&s], &[Some(id(&knots))], &[0.0, 2.0], &[]);
        assert_eq!(got, Err(NotTraced::SkinMovedKnots));
    }

    #[test]
    fn an_edge_with_no_recorded_curve_is_not_traced() {
        let knots = [0.0, 1.0, 2.0];
        let s = spans(&knots, &[1, 2]);
        // edge 2 has no curve recorded
        let edge_curves = vec![(EdgeId::from_index(1), 0)];
        let got = layer_sources(&edge_curves, &[&s], &[Some(id(&knots))], &knots, &[]);
        assert_eq!(got, Err(NotTraced::EdgeUntraced));
        // and a loop with a break too few for its edges
        let short = spans(&[0.0, 2.0], &[1, 2]);
        let got = layer_sources(
            &[(EdgeId::from_index(1), 0), (EdgeId::from_index(2), 1)],
            &[&short],
            &[Some(id(&knots))],
            &knots,
            &[],
        );
        assert_eq!(got, Err(NotTraced::EdgeUntraced));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
