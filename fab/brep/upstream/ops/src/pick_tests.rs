
    use super::*;
    use crate::{make_box, make_cylinder};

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
        // a distance whose solve answers with a kernel status passes its entity over (the
        // capi skips any status other than success); any other kernel error fails the pick
        let failing = |e: fn() -> solidcore::SolidError| {
            move |x: usize, p: Point3| {
                answer(if x == 0 {
                    Err(e())
                } else {
                    Ok((at[x] - p.x).abs())
                })
            }
        };
        let status = || {
            solidcore::error::Failure::new(
                "test::q",
                solidcore::error::boolean::BooleanFailure::TreeBooleanFailed,
            )
            .into_error()
        };
        assert_eq!(
            nearest(3, &pts(&[0.1]), 1.0, 1e-6, failing(status)).unwrap(),
            Ok(vec![1])
        );
        let invalid = || solidcore::SolidError::invalid_input("test::q", "owner");
        assert!(matches!(
            nearest(3, &pts(&[0.1]), 1.0, 1e-6, failing(invalid)),
            Err(solidcore::SolidError::InvalidInput { .. })
        ));
        let unported = || solidcore::SolidError::unported("Sm::X", "u");
        assert!(matches!(
            nearest(3, &pts(&[0.1]), 1.0, 1e-6, failing(unported)),
            Err(solidcore::SolidError::Unported { .. })
        ));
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
        // The same allowance from a box alone, as a body another kernel holds gives it.
        assert_eq!(stored_allowance([0.0; 3], [0.1; 3], 1e-6).unwrap(), 1e-3);
        assert!(
            (stored_allowance([0.0; 3], [3000.0, 4000.0, 0.0], 1e-6).unwrap() - 5.0).abs() < 1e-12
        );
        assert_eq!(
            stored_allowance([0.0; 3], [f64::NAN, 0.0, 0.0], 1e-6),
            Err(Error::Argument)
        );
        for tolerance in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, -1e-3] {
            assert_eq!(
                stored_allowance([0.0; 3], [3.0, 4.0, 12.0], tolerance),
                Err(Error::Argument),
                "{tolerance}"
            );
        }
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

    /// On a cylinder r 5 about z (z 0 to 10), a pick on its top rim at [0, 5, 10]: swept along z
    /// the cylinder is run along, so the top ends the sweep; slanted along [0, 1, 1] neither is,
    /// and a plane and a cylinder meeting square at the rim leave no face to choose, as two
    /// planes at an angle do (it was no edge pick when only flat faces could be both).
    #[test]
    fn an_edge_pick_between_a_plane_and_a_curved_face_at_an_angle_is_both() {
        let body = make_cylinder([0.0; 3], 5.0, 10.0).unwrap();
        let (record, order) = body.to_record().unwrap();
        let top = (0..record.faces.len())
            .find(|&f| {
                body.point_on_face(&order, f, [0.0, 0.0, 10.0], 1e-6)
                    .unwrap()
                    .is_some()
            })
            .unwrap();
        let rim = [0.0, 5.0, 10.0];
        assert_eq!(
            edge_end(&record, rim, [0.0, 0.0, 1.0], 1.0).unwrap(),
            EdgeEnd::Face(top)
        );
        assert_eq!(
            edge_end(&record, rim, [0.0, 1.0, 1.0], 1.0).unwrap(),
            EdgeEnd::Both
        );
    }

    /// On a 10 x 20 x 30 box swept along z: a pick on a top edge (between the top and a side the
    /// sweep runs along) and one on a top corner take the top face, the one face there that ends
    /// the sweep; along x both faces at the edge are run along, so it is no edge pick; slanted,
    /// neither is, and the two square planes meet at an angle. A pick on the top's middle is
    /// farther than the tolerance from every edge, and one half way between two edges is none of
    /// them.
    #[test]
    fn an_edge_pick_for_an_extrusion_takes_the_face_that_ends_it() {
        let body = make_box([0.0; 3], [10.0, 20.0, 30.0]).unwrap();
        let (record, order) = body.to_record().unwrap();
        let top_point = [5.0, 10.0, 30.0];
        let top = (0..record.faces.len())
            .find(|&f| {
                body.point_on_face(&order, f, top_point, 1e-6)
                    .unwrap()
                    .is_some()
            })
            .unwrap();
        let z = [0.0, 0.0, 1.0];
        assert_eq!(
            edge_end(&record, [5.0, 0.0, 30.0], z, 1.0).unwrap(),
            EdgeEnd::Face(top)
        );
        assert_eq!(
            edge_end(&record, [5.0, 0.01, 29.99], z, 1.0).unwrap(),
            EdgeEnd::Face(top)
        );
        assert_eq!(
            edge_end(&record, [0.0, 0.0, 30.0], z, 1.0).unwrap(),
            EdgeEnd::Face(top)
        );
        assert_eq!(
            edge_end(&record, [5.0, 0.0, 30.0], [1.0, 0.0, 0.0], 1.0).unwrap(),
            EdgeEnd::NotEdge
        );
        assert_eq!(
            edge_end(&record, [5.0, 0.0, 30.0], [0.0, 1.0, 1.0], 1.0).unwrap(),
            EdgeEnd::Both
        );
        assert_eq!(
            edge_end(&record, top_point, z, 1.0).unwrap(),
            EdgeEnd::NotEdge
        );
        // 5 from the edges at x 0 and 10, 10 from those at y 0 and 20: not clearly nearer
        assert_eq!(
            edge_end(&record, top_point, z, 6.0).unwrap(),
            EdgeEnd::NotEdge
        );
        assert_eq!(
            edge_end(&record, [5.0, 0.0, 30.0], [0.0; 3], 1.0),
            Err(Error::Argument)
        );
        assert_eq!(
            edge_end(&record, [5.0, f64::NAN, 30.0], z, 1.0),
            Err(Error::Argument)
        );
        assert_eq!(
            edge_end(&record, [5.0, 0.0, 30.0], z, 0.0),
            Err(Error::Argument)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
