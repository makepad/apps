
    use super::{same_normal_direction, sort_records, validate, validate_with_cancel};

    const P: [[f64; 3]; 5] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [-1.0, 0.0, 0.0],
    ];

    #[test]
    fn accepts_open_and_closed_manifolds_and_disconnected_vertex_links() {
        assert!(validate(&[], &[]).is_ok());
        assert!(validate(&[0, 1, 2, 1, 3, 2], &P).is_ok());
        assert!(validate(&[0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3], &P).is_ok());
        assert!(validate(&[0, 1, 2, 0, 3, 4], &P).is_ok());
    }

    #[test]
    fn rejects_invalid_topology() {
        assert!(validate(&[0, 1], &P).is_err());
        assert!(validate(&[0, 1, 5], &P).is_err());
        assert!(validate(&[0, 1, 1], &P).is_err());
        assert!(validate(&[0, 1, 2, 2, 1, 0], &P).is_err());
        assert!(validate(&[0, 1, 2, 0, 1, 3], &P).is_err());
        assert!(validate(&[0, 1, 2, 1, 0, 3, 0, 1, 4], &P).is_err());
    }

    #[test]
    fn protects_only_boundary_and_sharp_edge_endpoints() {
        let indices = [
            0, 1, 4, 0, 4, 3, 1, 2, 5, 1, 5, 4, 3, 4, 7, 3, 7, 6, 4, 5, 8, 4, 8, 7,
        ];
        let mut positions = [[0.0; 3]; 9];
        for y in 0..3 {
            for x in 0..3 {
                positions[y * 3 + x] = [x as f64, y as f64, 0.0];
            }
        }
        let boundary = vec![true, true, true, true, false, true, true, true, true];
        assert_eq!(validate(&indices, &positions).unwrap(), boundary);
        for y in 0..3 {
            positions[y * 3 + 2][2] = 1.0;
        }
        assert_eq!(validate(&indices, &positions).unwrap(), vec![true; 9]);
    }

    #[test]
    fn normal_directions_ignore_magnitude_but_not_invalid_or_opposite_vectors() {
        assert!(same_normal_direction([0.0, 0.0, 1.0], [0.0, 0.0, 2.0]));
        assert!(same_normal_direction(
            [f64::MAX, f64::MAX, 0.0],
            [f64::MIN_POSITIVE, f64::MIN_POSITIVE, 0.0],
        ));
        assert!(!same_normal_direction([0.0; 3], [0.0; 3]));
        assert!(!same_normal_direction([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]));
        assert!(!same_normal_direction(
            [f64::NAN, 0.0, 1.0],
            [0.0, 0.0, 1.0]
        ));
        assert!(!same_normal_direction(
            [f64::INFINITY, 0.0, 1.0],
            [1.0, 0.0, 0.0]
        ));
    }

    #[test]
    fn a_seam_at_one_edge_endpoint_protects_the_other_endpoint() {
        let positions = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.5, 0.0],
        ];
        let indices = [0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4];
        let mut normals = [[0.0, 0.0, 1.0]; 12];
        let protected = |normals: &[[f64; 3]]| {
            validate_with_cancel(&indices, &positions, Some(normals), &mut || false)
                .map(|topology| topology.protected)
        };
        assert_eq!(
            protected(&normals).unwrap(),
            vec![true, true, true, true, false]
        );
        normals[1] = [0.0, 0.0, 2.0];
        assert_eq!(
            protected(&normals).unwrap(),
            vec![true, true, true, true, false]
        );
        normals[1] = [1.0, 0.0, 0.0];
        assert_eq!(protected(&normals).unwrap(), vec![true; 5]);
        assert!(protected(&[]).is_err());
    }

    #[test]
    fn integer_record_sort_orders_ties_and_cancels_during_its_work() {
        let original: Vec<_> = (0..20_000).rev().map(|value| (value % 31, value)).collect();
        let mut expected = original.clone();
        expected.sort_unstable();
        let mut ordered = original.clone();
        sort_records(&mut ordered, &mut || false).unwrap();
        assert_eq!(ordered, expected);
        let mut cancelled = original;
        let mut checks = 0;
        let error = sort_records(&mut cancelled, &mut || {
            checks += 1;
            checks == 3
        })
        .unwrap_err();
        assert!(error.is_cancelled());
        assert_eq!(
            checks, 3,
            "cancelled sorting must not keep comparing records"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
