
    use super::*;
    use crate::make_box;

    /// The rule on plain numbers: entities at 0, 1 and 3 on a line, the points' x their place.
    #[test]
    fn the_nearest_within_tolerance_is_picked_unless_two_are_equally_near() {
        let at = [0.0f64, 1.0, 3.0];
        let d = |x: usize, p: Point3| Ok(Some((at[x] - p.x).abs()));
        let pts =
            |xs: &[f64]| -> Vec<Point3> { xs.iter().map(|&x| Point3::new(x, 0.0, 0.0)).collect() };
        assert_eq!(nearest(3, &pts(&[0.9]), 0.5, 1e-6, d).unwrap(), Ok(vec![1]));
        assert_eq!(
            nearest(3, &pts(&[2.0]), 0.5, 1e-6, d).unwrap(),
            Err(Miss::None(0))
        );
        // half way between 0 and 1, both within 1: ambiguous, at the second point
        assert_eq!(
            nearest(3, &pts(&[1.0, 0.5]), 1.0, 1e-6, d).unwrap(),
            Err(Miss::Ambiguous(1))
        );
        // each point has its own answer: the same entity twice is given twice
        assert_eq!(
            nearest(3, &pts(&[3.1, 2.9]), 0.5, 1e-6, d).unwrap(),
            Ok(vec![2, 2])
        );
        // an entity passed over is never the nearest
        let skip = |x: usize, p: Point3| Ok((x != 1).then(|| (at[x] - p.x).abs()));
        assert_eq!(
            nearest(3, &pts(&[0.9]), 0.5, 1e-6, skip).unwrap(),
            Err(Miss::None(0))
        );
    }

    /// On a 10 x 20 x 30 box: an edge's middle picks that edge (its closest point is the point,
    /// distance 0, and its two end vertices are the box's corners at x 0 and 10); a corner is
    /// equally near its three edges; a point 5 away from everything picks none at tolerance 1.
    #[test]
    fn a_box_s_edges_and_vertices_are_picked_by_point() {
        let b = make_box([0.0; 3], [10.0, 20.0, 30.0]).unwrap();
        let [_, n_edges, n_vertices] = b.counts().unwrap();
        assert_eq!((n_edges, n_vertices), (12, 8));
        let middle = [5.0, 0.0, 0.0];
        let picked = edges(&b, &[middle, middle], 0.1).unwrap().unwrap();
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0], picked[1]);
        assert!(picked[0] < n_edges);
        // every edge's middle picks a different edge
        let middles = [
            [5.0, 0.0, 0.0],
            [5.0, 20.0, 0.0],
            [5.0, 0.0, 30.0],
            [5.0, 20.0, 30.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 30.0],
            [10.0, 10.0, 30.0],
            [0.0, 0.0, 15.0],
            [10.0, 0.0, 15.0],
            [0.0, 20.0, 15.0],
            [10.0, 20.0, 15.0],
        ];
        let mut all = edges(&b, &middles, 0.1).unwrap().unwrap();
        all.sort_unstable();
        assert_eq!(all, (0..12).collect::<Vec<_>>());
        assert_eq!(
            edges(&b, &[middle, [10.0, 20.0, 30.0]], 0.1).unwrap(),
            Err(Miss::Ambiguous(1))
        );
        assert_eq!(
            edges(&b, &[[5.0, -5.0, 0.0]], 1.0).unwrap(),
            Err(Miss::None(0))
        );
        // the same point picks its edge at a tolerance that reaches it
        assert_eq!(
            edges(&b, &[[5.0, -5.0, 0.0]], 6.0).unwrap(),
            Ok(vec![picked[0]])
        );

        let corner = vertices(&b, &[[10.0, 20.0, 30.0], [0.0, 0.0, 0.0]], 0.1)
            .unwrap()
            .unwrap();
        assert_ne!(corner[0], corner[1]);
        assert!(corner.iter().all(|&v| v < n_vertices));
        // half way along an edge 10 long, its two ends are 5 away each: ambiguous at 6, none at 1
        assert_eq!(
            vertices(&b, &[middle], 6.0).unwrap(),
            Err(Miss::Ambiguous(0))
        );
        assert_eq!(vertices(&b, &[middle], 1.0).unwrap(), Err(Miss::None(0)));
        // no points pick nothing
        assert_eq!(edges(&b, &[], 0.1).unwrap(), Ok(Vec::new()));
    }

    /// The 3 x 4 x 12 box has diagonal 13, so saved hits may be 0.013 away. Its bottom
    /// face and bottom front edge accept a 0.01 offset, refuse 0.02 and never substitute a
    /// different face or edge. A point on their untrimmed support beyond the box is refused.
    #[test]
    fn stored_hits_validate_the_named_trimmed_entity_with_exact_scale() {
        let body = make_box([0.0; 3], [3.0, 4.0, 12.0]).unwrap();
        let (record, order) = body.to_record().unwrap();
        assert_eq!(
            stored_tolerance(&body, record.tolerance).unwrap(),
            13.0 * 1e-3
        );
        let face_point = [1.5, 2.0, 0.0];
        let face = (0..record.faces.len())
            .find(|&face| {
                body.point_on_face(&order, face, face_point, 1e-6)
                    .unwrap()
                    .is_some()
            })
            .unwrap();
        assert!(stored_face(&record, face, face_point).unwrap());
        assert!(stored_face(&record, face, [1.5, 2.0, 0.01]).unwrap());
        assert!(!stored_face(&record, face, [1.5, 2.0, 0.02]).unwrap());
        assert!(!stored_face(&record, face, [4.0, 2.0, 0.0]).unwrap());
        assert!((0..record.faces.len())
            .filter(|&other| other != face)
            .all(|other| !stored_face(&record, other, face_point).unwrap()));

        let edge_point = [1.5, 0.0, 0.0];
        let edge = (0..record.edges.len())
            .find(|&edge| {
                body.edge_closest_point(&order, edge, edge_point)
                    .unwrap()
                    .is_some_and(|p| p.distance < 1e-6)
            })
            .unwrap();
        assert!(stored_edge(&record, edge, edge_point).unwrap());
        assert!(stored_edge(&record, edge, [1.5, 0.01, 0.0]).unwrap());
        assert!(!stored_edge(&record, edge, [1.5, 0.02, 0.0]).unwrap());
        assert!(!stored_edge(&record, edge, [4.0, 0.0, 0.0]).unwrap());
        assert!((0..record.edges.len())
            .filter(|&other| other != edge)
            .all(|other| !stored_edge(&record, other, edge_point).unwrap()));
        assert_eq!(
            stored_face(&record, record.faces.len(), face_point),
            Err(Error::Argument)
        );
        assert_eq!(
            stored_edge(&record, record.edges.len(), edge_point),
            Err(Error::Argument)
        );
        assert_eq!(
            stored_face(&record, face, [f64::NAN, 0.0, 0.0]),
            Err(Error::Argument)
        );
        assert_eq!(
            stored_edge(&record, edge, [0.0, f64::INFINITY, 0.0]),
            Err(Error::Argument)
        );
    }

    #[test]
    fn stored_hit_allowance_keeps_absolute_and_record_tolerance_floors() {
        let body = make_box([0.0; 3], [0.1; 3]).unwrap();
        assert_eq!(stored_tolerance(&body, 1e-6).unwrap(), 1e-3);
        assert_eq!(stored_tolerance(&body, 0.02).unwrap(), 0.02);
        assert_eq!(stored_tolerance(&body, f64::INFINITY), Err(Error::Argument));
    }

    #[test]
    fn hostile_picks_are_refused() {
        let b = make_box([0.0; 3], [1.0; 3]).unwrap();
        for t in [0.0, -1.0, f64::NAN, f64::INFINITY, MAX_TOLERANCE] {
            assert_eq!(edges(&b, &[[0.0; 3]], t), Err(Error::Argument), "{t}");
            assert_eq!(vertices(&b, &[[0.0; 3]], t), Err(Error::Argument), "{t}");
        }
        assert_eq!(
            edges(&b, &[[f64::NAN, 0.0, 0.0]], 0.1),
            Err(Error::Argument)
        );
        assert_eq!(
            vertices(&b, &[[0.0, f64::INFINITY, 0.0]], 0.1),
            Err(Error::Argument)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
