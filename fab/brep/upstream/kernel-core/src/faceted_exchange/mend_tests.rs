
    use super::*;
    use crate::faceted_exchange::geometry::{Placement, ProfileExtrusion};

    fn block(x: f64, y: f64, z: f64, size: [f64; 3]) -> Mesh {
        ProfileExtrusion {
            profile: &[
                [0.0, 0.0],
                [size[0], 0.0],
                [size[0], size[1]],
                [0.0, size[1]],
            ],
            holes: &[],
            analytic_rings: &[],
            depth_mm: size[2],
            direction: [0.0, 0.0, 1.0],
            placement: &Placement {
                origin: [x, y, z],
                ..Placement::default()
            },
        }
        .to_mesh()
    }

    #[test]
    fn solids_that_touch_over_a_whole_face_become_one_solid() {
        let parts = [
            block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]),
            block(100.0, 0.0, 0.0, [50.0, 100.0, 100.0]),
        ];
        // Side by side as they come, the face between them is there twice.
        let mut side_by_side = parts[0].clone();
        side_by_side.push_face(&parts[1].positions, &parts[1].triangles);
        assert!(!shown_closed(&side_by_side));

        let joined = join(&parts);
        assert!(shown_closed(&joined));
        assert_eq!(joined.triangles.len(), 24 - 4);
        assert!(
            (joined.volume_mm3() - 1.5e6).abs() < 1e-3,
            "{}",
            joined.volume_mm3()
        );
    }

    #[test]
    fn a_surface_given_with_both_sides_keeps_one() {
        let mut pane = Mesh::default();
        let corners = [
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1000.0, 0.0, 1500.0],
            [0.0, 0.0, 1500.0],
        ];
        pane.push_face(&corners, &[[0, 1, 2], [0, 2, 3]]);
        pane.push_face(&corners, &[[0, 2, 1], [0, 3, 2]]);
        let joined = join(&[pane]);
        assert_eq!((joined.triangles.len(), joined.positions.len()), (2, 4));
        // And a closed box given twice is that box once, not nothing.
        let twice = join(&[
            block(0.0, 0.0, 0.0, [10.0, 10.0, 10.0]),
            block(0.0, 0.0, 0.0, [10.0, 10.0, 10.0]),
        ]);
        assert!(shown_closed(&twice));
        assert!((twice.volume_mm3() - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn faces_that_meet_part_way_along_an_edge_share_whole_edges() {
        // A box whose top is two rectangles, while the sides run the whole length: the
        // sides' top edges meet the rectangles' corners half way.
        let mut mesh = Mesh::default();
        let p = |x: f64, y: f64, z: f64| [x, y, z];
        let quad = |mesh: &mut Mesh, a: V3, b: V3, c: V3, d: V3| {
            mesh.push_face(&[a, b, c, d], &[[0, 1, 2], [0, 2, 3]]);
        };
        quad(
            &mut mesh,
            p(0., 0., 0.),
            p(0., 10., 0.),
            p(20., 10., 0.),
            p(20., 0., 0.),
        );
        quad(
            &mut mesh,
            p(0., 0., 5.),
            p(10., 0., 5.),
            p(10., 10., 5.),
            p(0., 10., 5.),
        );
        quad(
            &mut mesh,
            p(10., 0., 5.),
            p(20., 0., 5.),
            p(20., 10., 5.),
            p(10., 10., 5.),
        );
        quad(
            &mut mesh,
            p(0., 0., 0.),
            p(20., 0., 0.),
            p(20., 0., 5.),
            p(0., 0., 5.),
        );
        quad(
            &mut mesh,
            p(20., 10., 0.),
            p(0., 10., 0.),
            p(0., 10., 5.),
            p(20., 10., 5.),
        );
        quad(
            &mut mesh,
            p(0., 10., 0.),
            p(0., 0., 0.),
            p(0., 0., 5.),
            p(0., 10., 5.),
        );
        quad(
            &mut mesh,
            p(20., 0., 0.),
            p(20., 10., 0.),
            p(20., 10., 5.),
            p(20., 0., 5.),
        );
        mesh.weld().expect("valid mesh");
        assert!(!shown_closed(&mesh));
        let joined = join(&[mesh]);
        assert!(shown_closed(&joined), "{joined:?}");
        assert!(
            (joined.volume_mm3() - 1000.0).abs() < 1e-6,
            "{}",
            joined.volume_mm3()
        );
    }

    #[test]
    fn solids_that_touch_along_an_edge_stay_two_solids_in_one_mesh() {
        // Two boxes corner to corner, sharing the edge at x = 100, y = 100.
        let parts = [
            block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]),
            block(100.0, 100.0, 0.0, [100.0, 100.0, 100.0]),
        ];
        let mut side_by_side = parts[0].clone();
        side_by_side.push_face(&parts[1].positions, &parts[1].triangles);
        assert!(!shown_closed(&side_by_side));

        let joined = join(&parts);
        assert!(shown_closed(&joined));
        assert_eq!((joined.triangles.len(), joined.positions.len()), (24, 16));
        assert!(
            (joined.volume_mm3() - 2e6).abs() < 1e-3,
            "{}",
            joined.volume_mm3()
        );
        // The corners told apart are where they were, to all but the last bit.
        let far = joined
            .positions
            .iter()
            .map(|p| p.iter().map(|c| (c - c.round()).abs()).fold(0.0, f64::max))
            .fold(0.0, f64::max);
        assert!(far < 1e-9, "{far}");
        // One shell given as both boxes comes apart the same way.
        assert!(shown_closed(&join(&[side_by_side])));
        // And each is a solid of its own for whoever wants them apart.
        let apart = solids(&joined);
        assert_eq!(apart.len(), 2);
        assert!(apart.iter().all(|one| shown_closed(one)
            && (one.volume_mm3() - 1e6).abs() < 1e-3
            && one.positions.len() == 8));
        // A box alone is one, and an open sheet is no solids to take apart.
        assert_eq!(solids(&parts[0]).len(), 1);
    }

    #[test]
    fn blocks_that_lie_against_each_other_are_one_solid_and_a_block_apart_is_another() {
        // As a wall comes cut round a window: a block, a narrower one standing on part of
        // its top; and a third that touches neither.
        let parts = [
            block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]),
            block(0.0, 0.0, 100.0, [50.0, 100.0, 100.0]),
            block(300.0, 0.0, 0.0, [100.0, 100.0, 100.0]),
        ];
        let joined = join(&parts);
        assert!(shown_closed(&joined));
        assert_eq!(islands(&joined).len(), 3);
        let mut apart = solids(&joined);
        apart.sort_by(|a, b| a.volume_mm3().total_cmp(&b.volume_mm3()));
        assert_eq!(apart.len(), 2);
        assert!(
            (apart[0].volume_mm3() - 1e6).abs() < 1e-3
                && (apart[1].volume_mm3() - 1.5e6).abs() < 1e-3
        );
        assert!(apart.iter().all(shown_closed));
    }

    #[test]
    fn a_solid_that_touches_itself_along_an_edge_is_closed() {
        // A square ring of four blocks, the last a step short, so that the first and the last
        // meet along one edge only: one solid, with four faces at that edge.
        let parts = [
            block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]),
            block(100.0, 0.0, 0.0, [100.0, 100.0, 100.0]),
            block(100.0, 100.0, 0.0, [100.0, 100.0, 100.0]),
            block(0.0, 100.0, 0.0, [100.0, 100.0, 100.0]),
        ];
        let mut shell = Mesh::default();
        for part in &parts[..3] {
            shell.push_face(&part.positions, &part.triangles);
        }
        let three = join(std::slice::from_ref(&shell));
        assert!(shown_closed(&three));
        assert!(
            (three.volume_mm3() - 3e6).abs() < 1e-3,
            "{}",
            three.volume_mm3()
        );
        // All four meet along the edge in the middle, two and two across it.
        let four = join(&parts);
        assert!(shown_closed(&four));
        assert!(
            (four.volume_mm3() - 4e6).abs() < 1e-3,
            "{}",
            four.volume_mm3()
        );
    }

    #[test]
    fn a_fin_of_no_area_on_an_edge_leaves_the_solid_closed() {
        // A box, and on one of its edges a triangle with its third corner on that edge,
        // there both ways round: what a face with a vertex on a straight run leaves.
        let mut shell = block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]);
        let fin = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [40.0, 0.0, 0.0]];
        shell.push_face(&fin, &[[0, 1, 2], [1, 0, 2]]);
        let joined = join(&[shell.clone()]);
        assert!(shown_closed(&joined));
        assert!(
            (joined.volume_mm3() - 1e6).abs() < 1e-3,
            "{}",
            joined.volume_mm3()
        );
        // The same beside another solid.
        let joined = join(&[shell, block(300.0, 0.0, 0.0, [10.0, 10.0, 10.0])]);
        assert!(shown_closed(&joined));
    }

    #[test]
    fn corners_a_hair_apart_are_one_whichever_side_of_a_grid_line_they_fall() {
        // Two boxes face to face, the second written with its numbers a few tenths of a
        // micrometre off, at a place where rounding to the micrometre parts them.
        let first = block(0.0, 0.0, 0.0, [100.0004, 100.0, 100.0]);
        let mut second = block(100.0, 0.0, 0.0, [50.0, 100.0, 100.0]);
        for p in &mut second.positions {
            if p[0] < 101.0 {
                p[0] = 100.0006;
            }
        }
        let joined = join(&[first, second]);
        assert!(shown_closed(&joined));
        assert_eq!(joined.triangles.len(), 24 - 4);
    }

    #[test]
    fn a_shell_with_one_facet_left_out_is_closed_with_it() {
        let mut shell = block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]);
        shell.triangles.pop();
        assert!(!shown_closed(&shell));
        let joined = join(&[shell]);
        assert!(shown_closed(&joined));
        assert!(
            (joined.volume_mm3() - 1e6).abs() < 1e-3,
            "{}",
            joined.volume_mm3()
        );
    }

    #[test]
    fn a_surface_whose_faces_look_either_way_is_closed_once_each_looks_outwards() {
        // A box with one of its faces written the other way round, as a surface model's
        // faces may be; and one written inside out altogether.
        let mut one_wrong = block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]);
        for t in one_wrong.triangles.iter_mut().take(2) {
            t.swap(1, 2);
        }
        let mut inside_out = block(0.0, 0.0, 0.0, [100.0, 100.0, 100.0]);
        inside_out.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        for surface in [one_wrong, inside_out] {
            assert!(!shown_closed(&surface) || surface.volume_mm3() < 0.0);
            let joined = join(&[surface]);
            assert!(shown_closed(&joined));
            assert!(
                (joined.volume_mm3() - 1e6).abs() < 1e-3,
                "{}",
                joined.volume_mm3()
            );
        }
    }

    #[test]
    fn faces_that_lie_on_each_other_in_part_lose_what_they_share() {
        let area = |points: &[V3], triangles: &[[u32; 3]]| -> f64 {
            triangles
                .iter()
                .map(|t| t.map(|i| points[i as usize]))
                .map(|[a, b, c]| {
                    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
                })
                .sum()
        };
        // A square of two triangles looking up, and inside it a smaller one looking down:
        // a face a cut left lying on the one it was cut from.
        let square = [
            [0.0, 0.0, 5.0],
            [100.0, 0.0, 5.0],
            [100.0, 100.0, 5.0],
            [0.0, 100.0, 5.0],
        ];
        let small = [
            [20.0, 20.0, 5.0],
            [60.0, 20.0, 5.0],
            [60.0, 70.0, 5.0],
            [20.0, 70.0, 5.0],
        ];
        let mut points: Vec<V3> = square.iter().chain(&small).copied().collect();
        let mut triangles = vec![[0, 1, 2], [0, 2, 3], [4, 6, 5], [4, 7, 6]];
        let mut part = vec![0; 4];
        assert!(flatten(&mut points, &mut triangles, &mut part));
        // What is left is the square less the small one, all looking up.
        assert!(
            (area(&points, &triangles) - (10_000.0 - 2_000.0)).abs() < 1e-6,
            "{}",
            area(&points, &triangles)
        );
        assert!(triangles
            .iter()
            .all(|t| area(&points, std::slice::from_ref(t)) > 0.0));
        assert_eq!(part.len(), triangles.len());

        // Looking the same way, the later gives way: the square is there once.
        let mut points: Vec<V3> = square.iter().chain(&small).copied().collect();
        let mut triangles = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let mut part = vec![0; 4];
        assert!(flatten(&mut points, &mut triangles, &mut part));
        assert!(
            (area(&points, &triangles) - 10_000.0).abs() < 1e-6,
            "{}",
            area(&points, &triangles)
        );
        // And faces that only meet along an edge are left alone.
        let mut triangles = vec![[0, 1, 2], [0, 2, 3]];
        assert!(!flatten(&mut points, &mut triangles, &mut vec![0; 2]));
    }

    #[test]
    fn what_is_open_in_the_file_stays_as_it_is() {
        let mut open = block(0.0, 0.0, 0.0, [10.0, 10.0, 10.0]);
        open.triangles.truncate(10);
        let joined = join(&[open.clone()]);
        assert_eq!(joined.triangles.len(), 10);
        assert!(!shown_closed(&joined));
        assert!(join(&[]).triangles.is_empty() && join(&[Mesh::default()]).triangles.is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
