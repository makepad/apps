
    use super::*;

    #[test]
    fn radial_box_reuses_canonical_cube_ids_and_preserves_its_radius() {
        for spans in 1..=4 {
            let radial = radial_box(2.0, spans).unwrap();
            let cube = build(Primitive::Box, [2.0; 3], [spans; 3], [0.0; 2], &[]).unwrap();
            assert_eq!(radial.faces, cube.faces);
            assert_eq!(radial.points.len(), cube.points.len());
            for (point, source) in radial.points.iter().zip(&cube.points) {
                assert!((point.length() - 1.0).abs() < 1e-14);
                assert!(point.cross(*source).length() < 1e-14);
                assert!(point.dot(*source) > 0.0);
            }
        }
        assert!(radial_box(f64::NAN, 1).is_err());
        assert!(radial_box(2.0, usize::MAX).is_err());
    }

    #[test]
    fn pipe_sections_have_perpendicular_axes_through_nonplanar_turns() {
        let a = [Vec3::X, Vec3::Y];
        let b = [Vec3::Y, Vec3::Z];
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let axes = pipe_section(a, b, t).unwrap();
            assert!(affine_fit::proper_axes(axes, 1e-12));
            assert!(axes[0].cross(a[0] * (1.0 - t) + b[0] * t).length() < 1e-12);
        }
        assert!(pipe_section(a, [-a[0], -a[1]], 0.5).is_err());
    }

    #[test]
    fn pipe_face_budget_counts_the_end_caps_and_side_grids() {
        let path: Vec<_> = (0..17).map(|i| Vec3::Z * f64::from(i)).collect();
        assert!(matches!(
            build(Primitive::Pipe, [8.0; 3], [16, 16, 1], [0.0; 2], &path),
            Err(SolidError::InvalidInput {
                reason: "pipe cage exceeds the editable face budget",
                ..
            })
        ));
        let valid = build(Primitive::Pipe, [8.0; 3], [16, 13, 1], [0.0; 2], &path).unwrap();
        assert_eq!(valid.faces.len(), 2 * 32 * 32 + 4 * 32 * 13 * 16);
    }

    #[test]
    fn a_box_keeps_stable_oriented_faces_and_quadball_projects_to_its_radius() {
        let dims = [8.0, 10.0, 12.0];
        let box_cage = build(Primitive::Box, dims, [1; 3], [0.0; 2], &[]).unwrap();
        assert_eq!(box_cage.points.len(), 8);
        assert_eq!(box_cage.faces.len(), 6);
        assert_eq!(box_cage.faces[0], [0, 1, 2, 3]);
        assert_eq!(box_cage.points[0], Vec3::new(-4.0, -5.0, 6.0));
        assert!(build(Primitive::Sphere, dims, [usize::MAX; 3], [0.0; 2], &[]).is_err());
        let round = build(Primitive::Quadball, dims, [3; 3], [0.0; 2], &[]).unwrap();
        assert!(round
            .points
            .iter()
            .all(|point| (point.length() - 4.0).abs() < 1e-12));
    }

    #[test]
    fn flat_quad_control_offsets_follow_their_oriented_normal() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y];
        assert_eq!(
            offset_controls(&points, &[vec![0, 1, 2, 3]], -0.25).unwrap(),
            points.map(|point| point - Vec3::Z * 0.25)
        );
        assert!(offset_controls(&points, &[vec![0, 1, 2, 4]], 0.25).is_err());
    }

    #[test]
    fn ruled_strip_keeps_exact_rational_rows_and_rejects_a_parallel_move() {
        let seam = [[0.0, 0.0, 0.0, 1.0], [4.0, 0.0, 0.0, 2.0]];
        assert_eq!(
            ruled_strip(&seam, Vec3::Z).unwrap(),
            [seam[0], seam[1], [0.0, 0.0, 1.0, 1.0], [4.0, 0.0, 2.0, 2.0]]
        );
        assert!(ruled_strip(&seam, Vec3::X).is_err());
    }
    #[test]
    fn primitive_pipe_transport_is_continuous_near_the_z_y_negative_z_projection_singularity() {
        let path = |offset| {
            [
                Vec3::ZERO,
                Vec3::Z * 10.,
                (Vec3::Z + Vec3::Y) * 10.,
                Vec3::Y * 10. + Vec3::X * offset,
            ]
        };
        let original = path(0.);
        let saved = original;
        let baseline = build(
            Primitive::Pipe,
            [0.4, 0.4, 30.],
            [1, 3, 1],
            [0.; 2],
            &original,
        )
        .unwrap();
        assert_eq!(original, saved);
        for epsilon in [1e-2, 1e-4, 1e-6] {
            let mut pair = Vec::new();
            for sign in [-1., 1.] {
                let points = path(sign * epsilon);
                let saved = points;
                let cage = build(
                    Primitive::Pipe,
                    [0.4, 0.4, 30.],
                    [1, 3, 1],
                    [0.; 2],
                    &points,
                )
                .unwrap();
                assert_eq!(points, saved);
                assert_eq!(
                    cage.faces, baseline.faces,
                    "source control/face ordering stays fixed"
                );
                assert_eq!(cage.points.len(), baseline.points.len());
                let moved = cage
                    .points
                    .iter()
                    .zip(&baseline.points)
                    .map(|(&p, &q)| p.distance(q))
                    .fold(0.0_f64, f64::max);
                assert!(
                    moved < 4. * epsilon,
                    "epsilon={epsilon}, sign={sign}, displacement={moved}"
                );
                pair.push(cage);
            }
            let crossed = pair[0]
                .points
                .iter()
                .zip(&pair[1].points)
                .map(|(&p, &q)| p.distance(q))
                .fold(0.0_f64, f64::max);
            assert!(
                crossed < 8. * epsilon,
                "nearby opposite perturbations must not roll a section by pi"
            );
        }
    }

    #[test]
    fn pipe_transport_keeps_the_planar_limit_proper_without_changing_its_initial_seed() {
        use crate::geom::form_pipe::sweep::transport;
        assert_eq!(perpendicular(Vec3::Z).unwrap(), Vec3::Y);
        assert_eq!(perpendicular(Vec3::Y).unwrap(), -Vec3::Z);
        assert_eq!(perpendicular(-Vec3::Z).unwrap(), -Vec3::Y);
        let a = unit(Vec3::Y + Vec3::Z).unwrap();
        let b = unit(Vec3::Y - Vec3::Z).unwrap();
        let first = transport(Vec3::Y, Vec3::Z, a).unwrap();
        assert!(first.distance(b) < 1e-14);
        let second = transport(first, a, b).unwrap();
        assert!(second.distance(-a) < 1e-14);
        assert!(transport(second, b, -Vec3::Z).unwrap().distance(-Vec3::Y) < 1e-14);
        for epsilon in [-1e-3, -1e-5, -1e-7, 0., 1e-7, 1e-5, 1e-3] {
            let tangent = unit(Vec3::Y - Vec3::Z + Vec3::X * epsilon).unwrap();
            let up = transport(first, a, tangent).unwrap();
            assert!(affine_fit::proper_axes(
                [up, tangent.cross(up), tangent],
                1e-12
            ));
            assert!(up.distance(-a) < 2. * epsilon.abs() + 1e-14);
        }
        assert!(transport(Vec3::Y, Vec3::Z, -Vec3::Z).is_err());
        assert!(build(
            Primitive::Pipe,
            [0.4, 0.4, 30.],
            [1, 3, 1],
            [0.; 2],
            &[Vec3::ZERO, Vec3::Z, Vec3::ZERO]
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
