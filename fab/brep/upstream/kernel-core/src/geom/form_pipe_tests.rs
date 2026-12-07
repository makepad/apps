
    use super::*;

    #[test]
    fn network_preparation_deduplicates_and_clusters_in_stable_order() {
        let prepared = prepare_network(vec![
            vec![Vec3::ZERO, Vec3::ZERO, Vec3::X],
            vec![
                Vec3::X + Vec3::Y * (JOIN_TOLERANCE * 0.5),
                Vec3::X + Vec3::Y,
            ],
        ])
        .unwrap();
        assert_eq!(prepared.nodes, vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y]);
        assert_eq!(prepared.ends, vec![[0, 1], [1, 2]]);
        assert_eq!(prepared.paths[0], vec![Vec3::ZERO, Vec3::X]);
        assert_eq!(prepared.paths[1][0], Vec3::X);
        let closed = prepare_network(vec![vec![Vec3::ZERO, Vec3::X, Vec3::ZERO]]).unwrap();
        assert_eq!(closed.ends, vec![[0, 0]]);
        assert!(prepare_network(vec![vec![Vec3::ZERO, Vec3::ZERO]]).is_err());
        assert!(prepare_network(vec![vec![Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 0.0)]]).is_err());
        assert_eq!(outward_port(Vec3::X, 0).unwrap(), Vec3::X);
        assert_eq!(outward_port(Vec3::X, 1).unwrap(), -Vec3::X);
        assert!(outward_port(Vec3::X, 2).is_err());
    }

    #[test]
    fn sampling_respects_direction_and_trimming_follows_arc_length() {
        let a = [Vec3::ZERO, Vec3::X];
        let b = [Vec3::X * 10.0, Vec3::X];
        let path = sample(&[(&a, true), (&b, false)], 3, 1).unwrap();
        assert_eq!(path.len(), 7);
        assert_eq!(path[1], Vec3::X);
        assert_eq!(path[6], Vec3::X * 10.0);
        assert_eq!(
            trim(&[Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y], 0.5, 0.25).unwrap(),
            [Vec3::X * 0.5, Vec3::X, Vec3::X + Vec3::Y * 0.75]
        );
        assert!(trim(&a, 0.7, 0.3).is_err());
    }

    #[test]
    fn branch_clearance_responds_to_angle_and_rejects_a_folded_path() {
        let branch = |axis, diameter| ([Vec3::ZERO, axis], diameter);
        assert!(
            (clearance(&[branch(Vec3::X, 2.0), branch(Vec3::Y, 1.0)]).unwrap()
                - 2.2 * 0.75 * 2.0_f64.sqrt())
            .abs()
                < 1e-12
        );
        assert!(clearance(&[branch(Vec3::X, 2.0), branch(Vec3::X + Vec3::Y * 0.01, 1.0)]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
