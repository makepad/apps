
    use super::*;
    use crate::math::det;

    fn grid(n: u32) -> (Vec<[f64; 3]>, Vec<u32>) {
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for y in 0..=n {
            for x in 0..=n {
                positions.push([f64::from(x), f64::from(y), 0.0]);
            }
        }
        for y in 0..n {
            for x in 0..n {
                let a = y * (n + 1) + x;
                let b = a + 1;
                let c = a + n + 1;
                let d = c + 1;
                indices.extend([a, b, d, a, d, c]);
            }
        }
        (positions, indices)
    }

    fn area(positions: &[[f64; 3]], indices: &[u32]) -> f64 {
        indices
            .chunks_exact(3)
            .map(|t| {
                let [a, b, c] = [
                    positions[t[0] as usize],
                    positions[t[1] as usize],
                    positions[t[2] as usize],
                ];
                let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                assert!(cross > 0.0);
                cross * 0.5
            })
            .sum()
    }

    #[test]
    fn cancellation_stops_after_reduction_has_started() {
        let (positions, indices) = grid(100);
        let mut full_run_checks = 0;
        let complete = reduce_mesh_with_cancel(&positions, &indices, None, 1000, || {
            full_run_checks += 1;
            false
        })
        .unwrap();
        assert!(complete.reduced_triangles < complete.original_triangles);
        let stop_at = full_run_checks / 2;
        assert!(stop_at > 1);
        let mut checks = 0;
        let cancelled = reduce_mesh_with_cancel(&positions, &indices, None, 1000, || {
            checks += 1;
            checks >= stop_at
        });
        assert!(cancelled.unwrap_err().is_cancelled());
        assert_eq!(checks, stop_at, "cancelled work must not continue");
    }

    #[test]
    fn planar_grid_reduces_without_changing_area_or_boundary() {
        let (positions, indices) = grid(8);
        let result = reduce_mesh(&positions, &indices, None, 80).unwrap();
        assert!(result.reduced_triangles < result.original_triangles);
        assert!(result.reduced_triangles >= 80);
        assert_eq!(result.indices.len(), 3 * result.reduced_triangles);
        assert!(result.positions.len() < positions.len());
        assert_eq!(area(&result.positions, &result.indices), 64.0);
        for y in 0..=8 {
            for x in 0..=8 {
                if x == 0 || x == 8 || y == 0 || y == 8 {
                    assert!(result
                        .positions
                        .contains(&[f64::from(x), f64::from(y), 0.0]));
                }
            }
        }
    }

    #[test]
    fn an_interior_fan_reduces_to_fixed_boundary_and_keeps_corner_attributes() {
        let positions = [
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 0.],
            [0., 2., 0.],
            [1., 1., 0.],
        ];
        let faces = [0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4];
        let vertex_normals = [
            [0., 0., 1.],
            [0.6, 0., 0.8],
            [0., 0.6, 0.8],
            [-0.6, 0., 0.8],
            [0., -0.6, 0.8],
        ];
        let normals = faces.map(|i| vertex_normals[i as usize]);
        let result = reduce_mesh(&positions, &faces, Some(&normals), 2).unwrap();
        assert_eq!(result.reduced_triangles, 2);
        assert_eq!(result.positions, positions[..4]);
        assert_eq!(area(&result.positions, &result.indices), 4.);
        let mut edges = std::collections::BTreeMap::new();
        for t in result.indices.chunks_exact(3) {
            for [a, b] in [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]] {
                *edges.entry([a.min(b), a.max(b)]).or_insert(0) += 1;
            }
        }
        let boundary: Vec<_> = edges
            .into_iter()
            .filter_map(|(edge, n)| (n == 1).then_some(edge))
            .collect();
        assert_eq!(boundary, [[0, 1], [0, 3], [1, 2], [2, 3]]);
        let expected: Vec<_> = result
            .indices
            .iter()
            .map(|&i| vertex_normals[i as usize])
            .collect();
        assert_eq!(result.corner_normals, Some(expected));
    }

    #[test]
    fn reduction_reaches_the_budget_when_triangle_parity_differs() {
        let mut positions = vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 0.],
            [0., 2., 0.],
            [1., 1., 0.],
        ];
        let mut faces = vec![0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4];
        let even = reduce_mesh(&positions, &faces, None, 3).unwrap();
        assert_eq!(even.reduced_triangles, 2);
        assert_eq!(area(&even.positions, &even.indices), 4.0);
        assert!(!even.closed);

        // A disconnected, protected triangle changes the parity but adds no
        // eligible collapse. The square fan must still lose two faces.
        positions.extend([[4., 0., 0.], [6., 0., 0.], [4., 1., 0.]]);
        faces.extend([5, 6, 7]);
        let odd = reduce_mesh(&positions, &faces, None, 4).unwrap();
        assert_eq!(odd.reduced_triangles, 3);
        assert_eq!(area(&odd.positions, &odd.indices), 5.0);
        assert!(!odd.closed);
    }

    #[test]
    fn tilted_planar_grid_reduces_and_keeps_its_plane() {
        let (mut positions, indices) = grid(8);
        for p in &mut positions {
            let [x, y, _] = *p;
            *p = [x + y, x - y, x + 2.0 * y];
        }
        let result = reduce_mesh(&positions, &indices, None, 80).unwrap();
        assert!(result.reduced_triangles < result.original_triangles);
        assert!(result.positions.len() < positions.len());
        for p in &result.positions {
            assert!(positions.contains(p));
            assert_eq!(2.0 * p[2], 3.0 * p[0] - p[1]);
        }
    }

    #[test]
    fn normal_seams_are_preserved() {
        let (positions, indices) = grid(5);
        let normals: Vec<_> = indices
            .iter()
            .enumerate()
            .map(|(i, _)| [i as f64, 0.0, 1.0])
            .collect();
        let result = reduce_mesh(&positions, &indices, Some(&normals), 0).unwrap();
        assert_eq!(result.indices, indices);
        assert_eq!(result.corner_normals, Some(normals));
    }

    #[test]
    fn a_corner_normal_seam_at_only_one_endpoint_protects_the_edge() {
        let positions = [
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 0.],
            [0., 2., 0.],
            [1., 1., 0.],
        ];
        let indices = [0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4];
        let mut normals = [[0., 0., 1.]; 12];
        normals[1] = [0.6, 0., 0.8];
        let result = reduce_mesh(&positions, &indices, Some(&normals), 2).unwrap();
        assert_eq!(result.indices, indices);
        assert_eq!(result.corner_normals.as_deref(), Some(normals.as_slice()));

        // A change in length alone does not create a shading seam.
        normals[1] = [0., 0., 1.];
        normals[2] = [0., 0., 2.];
        let result = reduce_mesh(&positions, &indices, Some(&normals), 2).unwrap();
        assert_eq!(result.reduced_triangles, 2);
        assert_eq!(area(&result.positions, &result.indices), 4.);
    }

    #[test]
    fn gently_curved_scan_reduces() {
        let (mut positions, indices) = grid(8);
        for p in &mut positions {
            p[2] = 0.01 * (p[0] * p[0] + p[1] * p[1]) + 0.001 * ((p[0] + p[1]) % 2.0);
        }
        let result = reduce_mesh(&positions, &indices, None, 80).unwrap();
        assert!(result.reduced_triangles < result.original_triangles);
        assert!(result.reduced_triangles >= 80);
        assert_eq!(result.indices.len(), 3 * result.reduced_triangles);
    }

    #[test]
    fn malformed_meshes_are_refused() {
        let (positions, indices) = grid(2);
        assert!(reduce_mesh(&positions, &[0, 1], None, 0).is_err());
        assert!(reduce_mesh(&positions, &[0, 1, u32::MAX], None, 0).is_err());
        assert!(reduce_mesh(&positions, &indices, Some(&[]), 0).is_err());
        assert!(reduce_mesh(&positions, &[0, 1, 4, 0, 1, 3], None, 0).is_err());
        let mut bad = positions;
        bad[0][0] = f64::NAN;
        assert!(reduce_mesh(&bad, &indices, None, 0).is_err());
    }

    #[test]
    fn a_repeated_cube_facet_is_removed_before_topology_and_crease_checks() {
        let positions = [
            [0., 0., 0.],
            [0., 50., 0.],
            [50., 50., 0.],
            [50., 0., 0.],
            [0., 0., 50.],
            [50., 0., 50.],
            [50., 50., 50.],
            [0., 50., 50.],
        ];
        // Six outward square faces, each triangulated once. All corners lie on a sharp crease.
        let unique = [
            0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 0, 3, 5, 0, 5, 4, 1, 7, 6, 1, 6, 2, 0, 4, 7, 0, 7,
            1, 3, 2, 6, 3, 6, 5,
        ];
        let mut duplicated = unique.to_vec();
        duplicated.extend([3, 6, 5]);
        let reduced = reduce_mesh(&positions, &duplicated, None, 6).unwrap();
        assert_eq!(reduced.original_triangles, 13);
        assert_eq!(reduced.reduced_triangles, 12);
        assert_eq!(reduced.positions, positions);
        assert_eq!(reduced.indices, unique);
        assert_eq!(reduced.corner_normals, None);
    }

    #[test]
    fn cyclic_duplicate_facets_keep_the_first_winding_and_vertex_associated_normals() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        let indices = [2, 0, 1, 0, 1, 2, 1, 2, 0];
        let vertex_normals = [[0., 0., 1.], [1., 0., 1.], [0., 1., 1.]];
        let normals = indices.map(|vertex| vertex_normals[vertex as usize]);
        let reduced = reduce_mesh(&positions, &indices, Some(&normals), 3).unwrap();
        assert_eq!(reduced.original_triangles, 3);
        assert_eq!(reduced.reduced_triangles, 1);
        assert_eq!(reduced.positions, positions);
        assert_eq!(reduced.indices, [2, 0, 1]);
        assert_eq!(reduced.corner_normals, Some(normals[..3].to_vec()));
    }

    #[test]
    fn duplicate_normalization_feeds_the_same_reduction_as_the_unique_mesh() {
        let (positions, unique) = grid(2);
        let mut duplicated = unique.clone();
        duplicated.extend_from_slice(&unique[..3]);
        let expected = reduce_mesh(&positions, &unique, None, 4).unwrap();
        assert!(
            expected.reduced_triangles < expected.original_triangles,
            "the clean fixture must actually reduce"
        );
        let actual = reduce_mesh(&positions, &duplicated, None, 4).unwrap();
        assert_eq!(actual.original_triangles, 9);
        assert_eq!(expected.original_triangles, 8);
        assert_eq!(actual.reduced_triangles, expected.reduced_triangles);
        assert_eq!(actual.positions, expected.positions);
        assert_eq!(actual.indices, expected.indices);
        assert_eq!(actual.corner_normals, expected.corner_normals);
        assert_eq!(area(&actual.positions, &actual.indices), 4.);
    }

    #[test]
    fn duplicate_facets_with_conflicting_corner_normals_are_refused() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.]];
        let indices = [0, 1, 2, 1, 2, 0];
        let mut normals = [[0., 0., 1.]; 6];
        normals[3] = [1., 0., 1.];
        let error = reduce_mesh(&positions, &indices, Some(&normals), 1).unwrap_err();
        assert!(error.to_string().contains("conflicting corner normals"));
    }

    #[test]
    fn equal_positions_with_distinct_indices_are_not_welded_by_reduction() {
        let positions = [
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
        ];
        let indices = [0, 1, 2, 3, 4, 5];
        let result = reduce_mesh(&positions, &indices, None, 1).unwrap();
        assert_eq!(result.positions, positions);
        assert_eq!(result.indices, indices);
        assert_eq!(result.reduced_triangles, 2);
        assert!(!result.closed);
    }

    #[test]
    fn normalized_closedness_does_not_reverse_the_retained_input_winding() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [0., 0., 2.]];
        // An inward tetrahedron: the slanted face is [1,3,2], not outward [1,2,3].
        let unique = [0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2];
        let mut indices = unique.to_vec();
        indices.extend([1, 3, 2]);
        let result = reduce_mesh(&positions, &indices, None, 1).unwrap();
        assert_eq!(result.original_triangles, 5);
        assert_eq!(result.reduced_triangles, 4);
        assert!(result.closed, "each tetrahedron edge has two opposite uses");
        assert_eq!(
            result.indices, unique,
            "closedness does not claim outward orientation"
        );
        assert_eq!(result.positions, positions);
    }

    #[test]
    fn interleaved_duplicate_facets_keep_later_unique_corner_normal_blocks() {
        let positions = [
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 2., 0.],
            [5., 0., 0.],
            [7., 0., 0.],
            [5., 2., 0.],
        ];
        let indices = [0, 1, 2, 1, 2, 0, 3, 4, 5];
        let per_vertex = [
            [0., 0., 1.],
            [1., 0., 1.],
            [0., 1., 1.],
            [0., 0., 2.],
            [1., 0., 2.],
            [0., 1., 2.],
        ];
        let normals = indices.map(|i| per_vertex[i as usize]);
        let result = reduce_mesh(&positions, &indices, Some(&normals), 3).unwrap();
        assert_eq!(result.original_triangles, 3);
        assert_eq!(result.removed_duplicate_triangles, 1);
        assert_eq!(result.reduced_triangles, 2);
        assert_eq!(result.positions, positions);
        assert_eq!(result.indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(
            result.corner_normals,
            Some([&normals[..3], &normals[6..]].concat())
        );
        assert!(!result.closed);
    }

    #[test]
    fn mesh_body_workflow_restores_outward_duplicate_winding_and_corner_associations() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [0., 0., 2.]];
        let outward = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];
        let per_vertex = [[0., 0., 1.], [1., 0., 1.], [0., 1., 1.], [1., 1., 1.]];
        for reverse in [false, true] {
            let mut indices = outward.to_vec();
            if reverse {
                for triangle in indices.chunks_exact_mut(3) {
                    triangle.swap(1, 2);
                }
            }
            indices.extend_from_within(..3);
            let normals: Vec<_> = indices.iter().map(|&i| per_vertex[i as usize]).collect();
            let result = reduce_mesh_normalized_outward_with_cancel(
                &positions,
                &indices,
                Some(&normals),
                1,
                || false,
            )
            .unwrap();
            assert_eq!(result.indices, outward);
            assert_eq!(result.removed_duplicate_triangles, 1);
            assert_eq!(
                result.corner_normals,
                Some(outward.map(|i| per_vertex[i as usize]).to_vec())
            );
            assert!(result.closed);
        }
    }

    #[test]
    fn mesh_body_workflow_leaves_no_duplicate_inward_mesh_unchanged() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [0., 0., 2.]];
        let inward = [0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2];
        let expected = reduce_mesh(&positions, &inward, None, 1).unwrap();
        let actual =
            reduce_mesh_normalized_outward_with_cancel(&positions, &inward, None, 1, || false)
                .unwrap();
        assert_eq!(expected, actual);
        assert_eq!(actual.indices, inward);
        assert_eq!(actual.removed_duplicate_triangles, 0);
    }

    #[test]
    fn repaired_closed_orientation_checks_cancellation_during_volume_and_flip() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [0., 0., 2.]];
        let indices = [0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2, 0, 1, 2];
        let normals = [[0., 0., 1.]; 15];
        let prepared = reduce_mesh(&positions, &indices, Some(&normals), 1).unwrap();
        let mut calls = 0;
        finalize_repaired_closed_mesh(prepared.clone(), &mut || {
            calls += 1;
            false
        })
        .unwrap();
        assert!(
            calls >= 5,
            "entry, volume, indices, normals and exit are cancellable"
        );
        for stop in 1..=calls {
            let mut checks = 0;
            let error = finalize_repaired_closed_mesh(prepared.clone(), &mut || {
                checks += 1;
                checks == stop
            })
            .unwrap_err();
            assert!(error.is_cancelled());
            assert_eq!(checks, stop);
        }
    }

    #[test]
    fn repaired_closed_mesh_with_uncertified_zero_volume_has_a_typed_reason() {
        let positions = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [0.5, 0.5, 0.]];
        let indices = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3, 0, 2, 1];
        let mesh = reduce_mesh(&positions, &indices, None, 4).unwrap();
        assert!(mesh.closed);
        let error = finalize_repaired_closed_mesh(mesh, &mut || false).unwrap_err();
        assert_eq!(
            error.mass_failure(),
            Some(&crate::error::mass::MassFailure::MeshVolumeSignUncertain)
        );
    }

    #[test]
    fn shared_volume_keeps_rounded_arithmetic_and_refuses_overflow_sign() {
        let a = crate::math::Vec3::new(0., 0., 0.);
        let b = crate::math::Vec3::new(2., 0., 0.);
        let c = crate::math::Vec3::new(0., 2., 0.);
        let d = crate::math::Vec3::new(0., 0., 2.);
        let mut volume = volume::Volume::new(a);
        volume.add([b, c, d]);
        assert_eq!(volume.value(), 4. / 3.);
        let mut overflow = volume::Volume::certified(a);
        let huge = f64::MAX;
        overflow.add([
            crate::math::Vec3::new(huge, 0., 0.),
            crate::math::Vec3::new(0., huge, 0.),
            crate::math::Vec3::new(0., 0., huge),
        ]);
        assert_eq!(overflow.sign(), None);
    }

    #[test]
    fn repaired_closed_orientation_cancels_inside_each_large_output_pass() {
        let unit = [[0., 0., 0.], [2., 0., 0.], [0., 2., 0.], [0., 0., 2.]];
        let inward = [0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2];
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        for copy in 0..1500_u32 {
            positions.extend(unit.map(|[x, y, z]| [x + 4. * f64::from(copy), y, z]));
            indices.extend(inward.map(|i| i + copy * 4));
        }
        let mesh = ReducedMesh {
            positions,
            corner_normals: Some(vec![[0., 0., 1.]; indices.len()]),
            indices,
            original_triangles: 6001,
            removed_duplicate_triangles: 1,
            reduced_triangles: 6000,
            closed: true,
        };
        // Entry then the volume pass checks 0 and 4096, then each permutation pass.
        // These three stops are inside the long volume, index and corner-normal passes.
        for stop in [3, 5, 7] {
            let mut calls = 0;
            let error = finalize_repaired_closed_mesh(mesh.clone(), &mut || {
                calls += 1;
                calls == stop
            })
            .unwrap_err();
            assert!(error.is_cancelled());
            assert_eq!(calls, stop);
        }
    }

    #[test]
    fn shared_volume_is_translation_stable_and_certifies_each_winding() {
        use crate::math::Vec3;
        for shift in [0., det::powi(2_f64, 40)] {
            let origin = Vec3::new(shift, shift, shift);
            let points = [
                Vec3::new(shift + 2., shift, shift),
                Vec3::new(shift, shift + 2., shift),
                Vec3::new(shift, shift, shift + 2.),
            ];
            for reverse in [false, true] {
                let mut facet = points;
                if reverse {
                    facet.swap(1, 2);
                }
                let mut volume = volume::Volume::certified(origin);
                volume.add(facet);
                let expected: f64 = if reverse { -4. / 3. } else { 4. / 3. };
                assert_eq!(volume.value().to_bits(), expected.to_bits());
                assert_eq!(
                    volume.sign(),
                    Some(if reverse {
                        core::cmp::Ordering::Less
                    } else {
                        core::cmp::Ordering::Greater
                    })
                );
            }
        }
    }

    #[test]
    fn shared_volume_does_not_certify_a_nonzero_rounding_scale_cancellation() {
        use crate::math::Vec3;
        let a = Vec3::new(1.25, 0., 0.);
        let b = Vec3::new(0., 1.25, 0.);
        let c = Vec3::new(0., 0., 1.25);
        let larger_c = Vec3::new(0., 0., crate::geom::certified::next_up(1.25));
        let mut volume = volume::Volume::certified(Vec3::ZERO);
        volume.add([a, b, c]);
        volume.add([a, larger_c, b]);
        assert_ne!(
            volume.value(),
            0.,
            "the rounded sum alone has a nonzero sign"
        );
        assert_eq!(
            volume.sign(),
            None,
            "one-ULP imbalance is below this enclosure's proof"
        );
    }

    #[test]
    fn shared_volume_retains_legacy_bits_on_asymmetric_decimal_facets() {
        use crate::math::Vec3;
        let origin = Vec3::new(0.1, -0.7, 3.3);
        let facets = [
            [
                Vec3::new(1.1, 2.7, -3.2),
                Vec3::new(4.5, -0.2, 0.1),
                Vec3::new(-2.8, 1.3, 8.9),
            ],
            [
                Vec3::new(0.9, -7.1, 2.3),
                Vec3::new(-4.2, 3.5, 1.7),
                Vec3::new(2.1, 0.4, -0.8),
            ],
            [
                Vec3::new(11.7, 4.2, 0.9),
                Vec3::new(-0.3, 0.7, 1.9),
                Vec3::new(3.8, -2.1, 0.6),
            ],
        ];
        let mut old_six = 0.;
        let mut plain = volume::Volume::new(origin);
        let mut certified = volume::Volume::certified(origin);
        for [a, b, c] in facets {
            old_six += (a - origin).dot((b - origin).cross(c - origin));
            plain.add([a, b, c]);
            certified.add([a, b, c]);
        }
        let old_volume: f64 = old_six / 6.;
        assert_eq!(plain.value().to_bits(), old_volume.to_bits());
        assert_eq!(certified.value().to_bits(), old_volume.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
