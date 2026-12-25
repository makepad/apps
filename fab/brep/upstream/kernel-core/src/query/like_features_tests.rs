
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A hole of radius `r` along z at (x, y), from z = 0 to `depth`, as two half walls joined by
    /// two seam lines, with rims at both ends: walls and rims numbered from `wall0` and `edge0`.
    fn hole(
        x: f64,
        y: f64,
        r: f64,
        depth: f64,
        inward: bool,
        wall0: usize,
        edge0: usize,
    ) -> (Vec<Wall>, Vec<Rim>) {
        let circle = |z: f64| Rim::Circle {
            centre: v(x, y, z),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, 1.0, 0.0),
            radius: r,
        };
        // Edges: two bottom arcs, two top arcs, two seams.
        let rims = vec![
            circle(0.0),
            circle(0.0),
            circle(depth),
            circle(depth),
            Rim::Other,
            Rim::Other,
        ];
        let e = |k: usize| edge0 + k;
        let wall = |face: usize, edges: Vec<usize>| Wall {
            face,
            origin: v(x, y, -3.0),
            x: v(0.0, 2.0, 0.0),
            y: v(-1.0, 0.0, 0.0),
            radius: r,
            inward,
            edges,
        };
        (
            vec![
                wall(wall0, vec![e(0), e(4), e(2), e(5)]),
                wall(wall0 + 1, vec![e(1), e(5), e(3), e(4)]),
            ],
            rims,
        )
    }

    fn plate(holes: &[(f64, f64, f64, f64, bool)]) -> (Vec<Wall>, Vec<Rim>) {
        let (mut walls, mut rims) = (Vec::new(), Vec::new());
        for &(x, y, r, d, inward) in holes {
            let (w, e) = hole(x, y, r, d, inward, 10 + walls.len(), rims.len());
            walls.extend(w);
            rims.extend(e);
        }
        (walls, rims)
    }

    fn counts(groups: &[Vec<RoundFeature>]) -> Vec<usize> {
        groups.iter().map(Vec::len).collect()
    }

    #[test]
    fn four_like_holes_are_one_group_and_a_bigger_one_is_its_own() {
        let (walls, rims) = plate(&[
            (0.0, 0.0, 3.0, 8.0, true),
            (20.0, 0.0, 3.0, 8.0, true),
            (0.0, 20.0, 3.0, 8.0, true),
            (20.0, 20.0, 3.0, 8.0, true),
            (10.0, 10.0, 5.0, 8.0, true),
        ]);
        let groups = like_features(&walls, &rims, 1e-7).unwrap();
        assert_eq!(counts(&groups), vec![4, 1]);
        let first = &groups[0][0];
        assert_eq!(first.faces, vec![10, 11]);
        // Its four half rims; the two seams, each used by both walls, are none.
        assert_eq!(first.rims, vec![0, 1, 2, 3]);
        assert_eq!((first.radius, first.length, first.inward), (3.0, 8.0, true));
        assert_eq!(first.origin, v(0.0, 0.0, 0.0));
        assert_eq!(first.axis, v(0.0, 0.0, 1.0));
        assert_eq!(groups[1][0].faces, vec![18, 19]);
    }

    /// Radii and lengths within the tolerance of the group's first are like; past it they are not;
    /// a boss is never like a hole.
    #[test]
    fn sizes_are_alike_within_the_tolerance_and_a_boss_is_no_hole() {
        let tol = 1e-7;
        let (walls, rims) = plate(&[
            (0.0, 0.0, 3.0, 8.0, true),
            (20.0, 0.0, 3.0 + 0.9e-7, 8.0, true),
            (40.0, 0.0, 3.0 + 1.1e-7, 8.0, true),
            (60.0, 0.0, 3.0, 8.0 + 1e-3, true),
            (80.0, 0.0, 3.0, 8.0, false),
        ]);
        let groups = like_features(&walls, &rims, tol).unwrap();
        assert_eq!(counts(&groups), vec![2, 1, 1, 1]);
        assert!(!groups[3][0].inward);
    }

    /// A wall whose rim is not a circle square to its axis (a slanted cut, a slot's straight edge)
    /// is no round feature and is left out.
    #[test]
    fn walls_not_closed_between_two_square_circles_are_left_out() {
        let (mut walls, mut rims) =
            plate(&[(0.0, 0.0, 3.0, 8.0, true), (20.0, 0.0, 3.0, 8.0, true)]);
        // Tilt the second hole's top rims: radius 3 × sin ≈ 3e-3, past the tolerance.
        for r in &mut rims[8..10] {
            // x × y = (1e-3, 0, 1).
            if let Rim::Circle { x, .. } = r {
                *x = v(1.0, 0.0, -1e-3);
            }
        }
        assert_eq!(
            counts(&like_features(&walls, &rims, 1e-7).unwrap()),
            vec![1]
        );
        // An open half cylinder (one wall, its seams free) is no round feature either.
        walls.truncate(1);
        assert!(like_features(&walls, &rims, 1e-7).unwrap().is_empty());
    }

    /// A hole split into two bands by a circle at mid depth is one feature with the full length.
    #[test]
    fn a_hole_split_along_its_axis_is_one_feature() {
        let c = |z: f64| Rim::Circle {
            centre: v(0.0, 0.0, z),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, -1.0, 0.0),
            radius: 2.0,
        };
        let rims = vec![c(0.0), c(4.0), c(10.0), Rim::Other];
        let wall = |face: usize, edges: Vec<usize>| Wall {
            face,
            origin: v(0.0, 0.0, 0.0),
            x: v(1.0, 0.0, 0.0),
            y: v(0.0, 1.0, 0.0),
            radius: 2.0,
            inward: true,
            edges,
        };
        // Each band: its two rims and its seam twice.
        let walls = vec![wall(0, vec![0, 3, 1, 3]), wall(1, vec![1, 3, 2, 3])];
        let groups = like_features(&walls, &rims, 1e-7).unwrap();
        assert_eq!(counts(&groups), vec![1]);
        assert_eq!(
            (groups[0][0].faces.clone(), groups[0][0].length),
            (vec![0, 1], 10.0)
        );
        // The circle between the bands is used by both and the seam twice by each: the rims are
        // the two ends only.
        assert_eq!(groups[0][0].rims, vec![0, 2]);
    }

    #[test]
    fn bad_input_is_refused() {
        let (walls, rims) = plate(&[(0.0, 0.0, 3.0, 8.0, true)]);
        assert!(like_features(&walls, &rims, -1.0).is_err());
        assert!(like_features(&walls, &rims, f64::NAN).is_err());
        assert!(like_features(&walls, &rims[..2], 1e-7).is_err());
        let mut flat = walls.clone();
        flat[0].y = flat[0].x;
        assert!(like_features(&flat, &rims, 1e-7).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
