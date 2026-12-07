
    use super::*;

    #[test]
    fn orientation_filters_match_expansions() {
        let mut state = 0x1234_5678_9abc_def0_u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            f64::from((state >> 32) as i32) / 1.0e8
        };
        for _ in 0..1000 {
            let a = [next(), next(), next()];
            let b = [next(), next(), next()];
            let c = [next(), next(), next()];
            let d = [next(), next(), next()];
            for axis in 0..3 {
                assert_eq!(orient2(a, b, c, axis), orient2_exact(a, b, c, axis));
            }
            assert_eq!(orient3(a, b, c, d), orient3_exact(a, b, c, d));
        }
        let a = [0., 0., 0.];
        let b = [1., 1., 0.];
        let c = [2., 2. + f64::EPSILON * 2., 0.];
        for axis in 0..3 {
            assert_eq!(orient2(a, b, c, axis), orient2_exact(a, b, c, axis));
        }
        let d = [1., 1., f64::EPSILON];
        assert_eq!(orient3(a, b, c, d), orient3_exact(a, b, c, d));
        assert_eq!(
            orient3(a, b, c, [3., 3., 0.]),
            orient3_exact(a, b, c, [3., 3., 0.])
        );
    }

    #[test]
    fn structural_zero_orientations_match_exact() {
        assert_eq!(filtered_sign(0.0, 0.0, 1.0e-14), Some(0));
        assert_eq!(filtered_sign(0.0, 2.0, 1.0e-14), None);
        for axis in 0..3 {
            let mut a = [1., 2., 3.];
            let mut b = [4., 5., 6.];
            let mut c = [7., 8., 9.];
            let mut d = [10., 11., 12.];
            a[axis] = 5.;
            b[axis] = 5.;
            c[axis] = 5.;
            d[axis] = 5.;
            assert_eq!(orient3(a, b, c, d), orient3_exact(a, b, c, d));
            assert_eq!(orient3(a, b, c, d), Some(0));
            for projection in 0..3 {
                assert_eq!(
                    orient2(a, b, c, projection),
                    orient2_exact(a, b, c, projection)
                );
            }
        }
    }

    #[test]
    fn coplanar_separation_matches_existing_edge_checks() {
        fn legacy(ai: [usize; 3], a: Triangle, bi: [usize; 3], b: Triangle, axis: usize) -> bool {
            for i in 0..3 {
                let j = (i + 1) % 3;
                if coplanar_segment([ai[i], ai[j]], [a[i], a[j]], bi, b, axis).unwrap()
                    || coplanar_segment([bi[i], bi[j]], [b[i], b[j]], ai, a, axis).unwrap()
                {
                    return true;
                }
            }
            false
        }

        let points = [[0., 0.], [2., 0.], [0., 2.], [2., 2.], [1., 0.], [1., 1.]];
        let permutations = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for axis in 0..3 {
            let points = points.map(|p| match axis {
                0 => [3., p[0], p[1]],
                1 => [p[1], 3., p[0]],
                _ => [p[0], p[1], 3.],
            });
            let mut triangles = Vec::new();
            for i in 0..points.len() {
                for j in i + 1..points.len() {
                    for k in j + 1..points.len() {
                        if orient2(points[i], points[j], points[k], axis) != Some(0) {
                            triangles.push([i, j, k]);
                        }
                    }
                }
            }
            for &a_ids in &triangles {
                for &b_ids in &triangles {
                    if a_ids == b_ids {
                        continue;
                    }
                    for order_a in permutations {
                        for order_b in permutations {
                            let ai = order_a.map(|i| a_ids[i]);
                            let bi = order_b.map(|i| b_ids[i]);
                            let a = ai.map(|i| points[i]);
                            let b = bi.map(|i| points[i]);
                            let expected = legacy(ai, a, bi, b, axis);
                            if coplanar_separated(ai, a, bi, b, axis).unwrap() {
                                assert!(!expected, "{ai:?} {bi:?} axis {axis}");
                            }
                            assert_eq!(
                                conflicts(ai, a, bi, b),
                                expected,
                                "{ai:?} {bi:?} axis {axis}"
                            );
                        }
                    }
                }
            }
        }
        let a = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        for (b, expected) in [
            ([[0., 0., 0.], [-1., 0., 0.], [0., -1., 0.]], true),
            ([[1., 0., 0.], [3., 0., 0.], [2., -1., 0.]], true),
            ([[3., 0., 0.], [4., 0., 0.], [3., -1., 0.]], false),
            ([[3., 1., 0.], [4., 1., 0.], [3., 2., 0.]], false),
        ] {
            let ai = [0, 1, 2];
            let bi = [3, 4, 5];
            assert_eq!(legacy(ai, a, bi, b, 2), expected);
            assert_eq!(conflicts(ai, a, bi, b), expected);
            if expected {
                assert_eq!(coplanar_separated(ai, a, bi, b, 2), Some(false));
            }
        }
    }

    #[test]
    fn orientation_extremes_fall_back_and_duplicates_are_zero() {
        let a = [0., 0., 0.];
        for scale in [1.0e-200, 1.0e200] {
            let b = [scale, 0., 0.];
            let c = [0., scale, 0.];
            let d = [0., 0., scale];
            assert_eq!(orient2(a, b, c, 2), orient2_exact(a, b, c, 2));
            assert_eq!(orient3(a, b, c, d), orient3_exact(a, b, c, d));
            assert_eq!(orient2(a, b, a, 2), Some(0));
            assert_eq!(orient3(a, b, c, b), Some(0));
        }
        assert_eq!(orient3(a, a, a, [f64::INFINITY, 0., 0.]), None);
    }

    #[test]
    fn index_refits_removed_and_moved_faces() {
        let a = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let b = [[10., 0., 0.], [11., 0., 0.], [10., 1., 0.]];
        let triangles = [Some(a), Some(b), None];
        let mut tree = Bvh::new(triangles.len(), |id| triangles[id]);
        assert_eq!(tree.query(a, 0.), vec![0]);
        tree.update(0, None).unwrap();
        tree.update(2, Some(a)).unwrap();
        assert_eq!(tree.query(a, 0.), vec![2]);
        tree.update(2, Some(b)).unwrap();
        assert!(tree.query(a, 0.).is_empty());
        assert_eq!(tree.query(a, 10.), vec![1, 2]);
    }

    #[test]
    fn construction_permutation_keeps_bounds_with_stable_ids() {
        let triangles: Vec<_> = [8., 1., 6., 3., 10., 0., 5.]
            .into_iter()
            .map(|x| Some([[x, 0., 0.], [x + 0.25, 0., 0.], [x, 1., 0.]]))
            .collect();
        let mut calls = Vec::new();
        let mut tree = Bvh::new(triangles.len(), |id| {
            calls.push(id);
            triangles[id]
        });
        assert_eq!(calls, (0..triangles.len()).collect::<Vec<_>>());
        for (id, triangle) in triangles.iter().enumerate() {
            assert_eq!(tree.query(triangle.unwrap(), 0.), vec![id]);
        }
        tree.update(2, None).unwrap();
        tree.update(4, triangles[2]).unwrap();
        assert_eq!(tree.query(triangles[2].unwrap(), 0.), vec![4]);
        let invalid = [[f64::NAN, 0., 0.]; 3];
        tree.update(1, Some(invalid)).unwrap();
        assert!(tree.query(triangles[0].unwrap(), 0.).contains(&1));
        tree.update(1, None).unwrap();
        assert!(!tree.query(triangles[0].unwrap(), 0.).contains(&1));
    }

    #[test]
    fn overlap_traversal_short_circuits_and_matches_query_after_refits() {
        let a = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let b = [[10., 0., 0.], [11., 0., 0.], [10., 1., 0.]];
        let triangles = [Some(a), Some(b), Some(a), None, Some(b)];
        let mut tree = Bvh::new(triangles.len(), |id| triangles[id]);
        tree.update(0, Some(a)).unwrap();
        tree.update(2, None).unwrap();
        tree.update(3, Some(a)).unwrap();
        assert!(tree.face_bounds(2).unwrap().is_none());
        assert!(tree
            .face_bounds(3)
            .unwrap()
            .unwrap()
            .overlaps(Bounds::triangle(a), 0.));
        let fan = Bounds::triangle(a).union(Bounds::triangle(b));
        let mut fan_ids = Vec::new();
        assert!(!tree
            .any_overlapping_bounds(
                fan,
                0.,
                |id| {
                    fan_ids.push(id);
                    Ok(false)
                },
                &mut || false
            )
            .unwrap());
        fan_ids.sort_unstable();
        assert_eq!(fan_ids, vec![0, 1, 3, 4]);
        assert!(Bounds::triangle(a).overlaps(Bounds::triangle(b), f64::NAN));
        for padding in [0., 10., f64::NAN, -1.] {
            let expected = tree.query(a, padding);
            let mut visited = Vec::new();
            assert!(!tree.any_overlap(a, padding, |id| {
                visited.push(id);
                false
            }));
            assert_eq!(visited, expected);
            let mut count = 0;
            assert_eq!(
                tree.any_overlap(a, padding, |_| {
                    count += 1;
                    true
                }),
                !expected.is_empty()
            );
            assert_eq!(count, usize::from(!expected.is_empty()));
        }
        assert!(!Bvh::new(0, |_| None).any_overlap(a, 0., |_| true));
    }

    #[test]
    fn oversized_bvh_refuses_before_reading_triangles() {
        for len in [usize::MAX, 1usize << (usize::BITS - 1)] {
            let mut called = false;
            let result = Bvh::new_with_cancel(
                len,
                |_| {
                    called = true;
                    None
                },
                &mut || false,
            );
            assert!(matches!(
                result,
                Err(crate::SolidError::InvalidInput { .. })
            ));
            assert!(!called);
        }
    }

    #[test]
    fn cancellation_interrupts_overlap_traversal() {
        use std::cell::Cell;
        let triangle = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let tree = Bvh::new(super::super::CANCEL_STRIDE * 2, |_| Some(triangle));
        let started = Cell::new(false);
        let visited = Cell::new(0);
        let result = tree.any_overlapping_bounds(
            Bounds::triangle(triangle),
            0.,
            |_| {
                started.set(true);
                visited.set(visited.get() + 1);
                Ok(false)
            },
            &mut || started.get(),
        );
        assert!(result.unwrap_err().is_cancelled());
        assert!(visited.get() > 0 && visited.get() < tree.leaves.len());
    }

    #[test]
    fn shared_edge_permutations_and_uncertainty() {
        let a = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        for (point, expected) in [
            ([0., -1., 0.], false),
            ([1., 1., 0.], true),
            ([0., 0., 1.], false),
        ] {
            let b = [a[0], a[1], point];
            for order in [[0, 1, 2], [1, 0, 2], [2, 0, 1], [2, 1, 0]] {
                let ids = order.map(|id| if id == 2 { 3 } else { id });
                let tri = [b[order[0]], b[order[1]], b[order[2]]];
                assert_eq!(conflicts([0, 1, 2], a, ids, tri), expected);
                assert_eq!(conflicts(ids, tri, [0, 1, 2], a), expected);
            }
        }
        assert!(conflicts(
            [0, 1, 2],
            a,
            [0, 1, 3],
            [a[0], a[1], [1., 0., 0.]]
        ));
        assert!(conflicts(
            [0, 1, 2],
            a,
            [0, 1, 3],
            [a[0], [2.1, 0., 0.], [0., -1., 0.]]
        ));
    }

    #[test]
    fn adjacency_and_coplanar_overlaps() {
        let a = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        let edge = [[2., 0., 0.], [0., 0., 0.], [0., -2., 0.]];
        let overlap = [[2., 0., 0.], [0., 0., 0.], [1., 1., 0.]];
        let vertex = [[0., 0., 0.], [-1., 0., 0.], [0., -1., 0.]];
        assert!(!conflicts([0, 1, 2], a, [1, 0, 3], edge));
        assert!(conflicts([0, 1, 2], a, [1, 0, 3], overlap));
        assert!(!conflicts([0, 1, 2], a, [0, 3, 4], vertex));
        assert!(conflicts([0, 1, 2], a, [3, 4, 5], overlap));
        let contained = [[0.25, 0.25, 0.], [0.5, 0.25, 0.], [0.25, 0.5, 0.]];
        assert!(conflicts([0, 1, 2], a, [3, 4, 5], contained));
        let folded = [[2., 0., 0.], [0., 0., 0.], [0., 0., 1.]];
        assert!(!conflicts([0, 1, 2], a, [1, 0, 3], folded));
    }

    #[test]
    fn crossing_and_disjoint_sheets() {
        let a = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        let crossing = [[0.5, 0.5, -1.], [0.5, 0.5, 1.], [1., 0.5, 1.]];
        let above = [[0., 0., 0.1], [2., 0., 0.1], [0., 2., 0.1]];
        assert!(conflicts([0, 1, 2], a, [3, 4, 5], crossing));
        assert!(!conflicts([0, 1, 2], a, [3, 4, 5], above));
        assert!(conflicts([0, 1, 2], a, [3, 4, 5], [[0.; 3]; 3]));
        let tiny = [[0., 0., 0.], [1.0e-200, 0., 0.], [0., 1.0e-200, 0.]];
        assert!(conflicts([0, 1, 2], tiny, [3, 4, 5], above));
    }

    #[test]
    fn thin_sheet_crossing_and_separation() {
        let sheet = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        let disjoint = [[0.2, 0.2, 1.0e-8], [1., 0.2, 1.0e-8], [0.2, 1., 1.0e-8]];
        let crossing = [[0.2, 0.2, -1.0e-8], [1., 0.2, 1.0e-8], [0.2, 1., 1.0e-8]];
        assert!(!conflicts([0, 1, 2], sheet, [3, 4, 5], disjoint));
        assert!(conflicts([0, 1, 2], sheet, [3, 4, 5], crossing));
        assert!(conflicts([3, 4, 5], crossing, [0, 1, 2], sheet));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
