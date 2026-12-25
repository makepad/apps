
    use super::*;
    use solidcore_record::brep::{Curve, Edge, EdgeUseRef, Vertex};

    #[test]
    fn a_seam_runs_square_to_both_normals_and_a_point_lies_behind_a_face() {
        let along = seam_direction(Vec3::X * 2.0, Vec3::Y * 3.0).unwrap();
        assert!((along - Vec3::Z).len() < 1e-12, "{along:?}");
        assert!(seam_direction(Vec3::X, Vec3::X).is_none());
        // Straight on over a split line, square at a wall, back on itself over a fold.
        let on = |into: Vec3| seam_runs_straight_on(Vec3::X, Vec3::Y, into, 5e-3);
        assert!(on(Vec3::Y) && on(Vec3::new(0.0, 1.0, 4e-3)));
        assert!(!on(Vec3::new(0.0, 1.0, 6e-3)) && !on(Vec3::Z) && !on(-Vec3::Y) && !on(Vec3::X));
        let foot = Vec3::new(5.0, 1.0, 0.0);
        assert!(lies_behind(Vec3::new(0.0, 0.9, 7.0), foot, Vec3::Y));
        assert!(!lies_behind(Vec3::new(0.0, 1.1, 7.0), foot, Vec3::Y));
        assert!(!lies_behind(Vec3::new(0.0, 1.0, 7.0), foot, Vec3::Y));
    }

    /// A wall's foot from x = 0 to 20 (the seam, between the wall, face 0, and the floor, face
    /// 1), where the floor's cut edge runs on to x = 30 past one end and its side leaves square
    /// to the seam at the other, and the wall's sides rise from both: only the floor runs on,
    /// past x = 20, cut there by the plane facing +x.
    #[test]
    fn only_the_face_whose_free_edge_goes_on_along_the_seam_runs_on() {
        let points = [
            [0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [30.0, 0.0, 0.0],
            [0.0, 9.0, 0.0],
            [0.0, 0.0, 5.0],
            [20.0, 0.0, 5.0],
        ];
        let edge = |a: u32, b: u32, faces: &[u32]| Edge {
            curve: Curve::Line {
                start: points[a as usize],
                end: points[b as usize],
            },
            nurbs: None,
            interval: [0.0, 1.0],
            vertices: [a, b],
            tolerance: 1e-6,
            uses: faces
                .iter()
                .map(|&face| EdgeUseRef {
                    face,
                    r#loop: 0,
                    position: 0,
                    upper: false,
                })
                .collect(),
        };
        let r = Brep {
            version: 1,
            tolerance: 1e-6,
            regions: Vec::new(),
            shells: Vec::new(),
            faces: Vec::new(),
            edges: vec![
                edge(0, 1, &[0, 1]),
                // Named towards the seam's end, so read from its far end.
                edge(2, 1, &[1]),
                edge(0, 3, &[1]),
                edge(0, 4, &[0]),
                edge(1, 5, &[0]),
            ],
            vertices: points
                .iter()
                .map(|&point| Vertex {
                    point,
                    tolerance: 1e-6,
                })
                .collect(),
        };
        let found = faces_running_on(&r, &BTreeSet::from([0]));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].face, 1);
        let (o, n) = (found[0].square.origin, found[0].square.normal());
        assert!((o - Vec3::new(20.0, 0.0, 0.0)).len() < 1e-12, "{o:?}");
        assert!(n.cross(Vec3::X).len() < 1e-12, "{n:?}");
        // With the cut edge a seam too, the seam ends at x = 30, where nothing runs on.
        assert!(faces_running_on(&r, &BTreeSet::from([0, 1])).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
