
    use super::*;

    #[test]
    fn an_l_brackets_leg_is_extended_to_the_joint_line_through_ops() {
        let joint = planes_meeting(
            &OutwardPlane {
                point: [0.0, 1.0, 0.0],
                outward: [0.0, 1.0, 0.0],
            },
            &OutwardPlane {
                point: [1.0, 0.0, 0.0],
                outward: [1.0, 0.0, 0.0],
            },
        )
        .unwrap()
        .unwrap();
        let leg = [
            [2.0, 1.0, 0.0],
            [40.0, 1.0, 0.0],
            [40.0, 1.0, 20.0],
            [2.0, 1.0, 20.0],
        ];
        let moved = move_edge_onto_line(&leg, 3, &joint).unwrap().unwrap();
        let near = |p: &[f64; 3], x: f64, z: f64| {
            (p[0] - x).abs() < 1e-12 && (p[1] - 1.0).abs() < 1e-12 && (p[2] - z).abs() < 1e-12
        };
        assert!(moved.iter().any(|p| near(p, 1.0, 0.0)), "{moved:?}");
        assert!(moved.iter().any(|p| near(p, 1.0, 20.0)), "{moved:?}");
        assert_eq!(moved.len(), 4);
    }

    #[test]
    fn parallel_planes_have_no_joint_and_nonsense_is_refused() {
        let floor = OutwardPlane {
            point: [0.0, 0.0, 0.0],
            outward: [0.0, 0.0, 1.0],
        };
        let roof = OutwardPlane {
            point: [0.0, 0.0, 3.0],
            outward: [0.0, 0.0, -1.0],
        };
        assert_eq!(planes_meeting(&floor, &roof).unwrap(), None);
        let line = Line {
            point: [f64::NAN, 0.0, 0.0],
            direction: [0.0, 1.0, 0.0],
        };
        let sheet = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        assert!(move_edge_onto_line(&sheet, 0, &line).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
