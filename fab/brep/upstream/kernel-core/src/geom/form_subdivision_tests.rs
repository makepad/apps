
    use super::*;

    fn incidence(faces: &[Vec<usize>], count: usize) -> (Vec<StepEdge>, Vec<Vec<usize>>) {
        let mut lookup = std::collections::BTreeMap::<[usize; 2], usize>::new();
        let mut edges = Vec::<StepEdge>::new();
        for (face, vertices) in faces.iter().enumerate() {
            for (&a, &b) in vertices
                .iter()
                .zip(vertices.iter().cycle().skip(1))
                .take(vertices.len())
            {
                let key = [a.min(b), a.max(b)];
                if let Some(&id) = lookup.get(&key) {
                    edges.get_mut(id).unwrap().faces[1] = Some(face);
                } else {
                    lookup.insert(key, edges.len());
                    edges.push(StepEdge {
                        vertices: key,
                        faces: [Some(face), None],
                        sharpness: 0.0,
                    });
                }
            }
        }
        let mut incident = vec![Vec::new(); count];
        for (id, edge) in edges.iter().enumerate() {
            for &vertex in &edge.vertices {
                incident[vertex].push(id);
            }
        }
        (edges, incident)
    }

    #[test]
    fn quad_step_keeps_boundary_order_fractional_corners_and_affine_covariance() {
        let points = [
            Vec3::ZERO,
            Vec3::X * 2.0,
            (Vec3::X + Vec3::Y) * 2.0,
            Vec3::Y * 2.0,
        ];
        let faces = vec![vec![0, 1, 2, 3]];
        let (edges, incident) = incidence(&faces, 4);
        let result = step_points(&points, &faces, &edges, &incident, &[0.0; 4]).unwrap();
        assert_eq!(
            result,
            vec![
                Vec3::new(0.25, 0.25, 0.0),
                Vec3::new(1.75, 0.25, 0.0),
                Vec3::new(1.75, 1.75, 0.0),
                Vec3::new(0.25, 1.75, 0.0),
                Vec3::X,
                Vec3::new(2.0, 1.0, 0.0),
                Vec3::new(1.0, 2.0, 0.0),
                Vec3::Y,
                Vec3::new(1.0, 1.0, 0.0)
            ]
        );
        let transformed = points.map(|p| p * 2.0 + Vec3::Z * 7.0);
        assert_eq!(
            step_points(&transformed, &faces, &edges, &incident, &[0.0; 4]).unwrap(),
            result
                .iter()
                .map(|&p| p * 2.0 + Vec3::Z * 7.0)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            step_points(&points, &faces, &edges, &incident, &[0.5, 0.0, 0.0, 0.0]).unwrap()[0],
            Vec3::new(0.125, 0.125, 0.0)
        );
        assert_eq!(
            step_points(&points, &faces, &edges, &incident, &[10.0, 0.0, 0.0, 0.0]).unwrap()[0],
            Vec3::ZERO
        );
        assert_eq!([0.5, 1.5, 10.0].map(decay_sharpness), [0.0, 0.5, 10.0]);
        let mut hostile = incident.clone();
        hostile[0][0] = usize::MAX;
        assert!(step_points(&points, &faces, &edges, &hostile, &[0.0; 4]).is_err());
        assert!(step_points(
            &points,
            &[vec![0, 1, 2, usize::MAX]],
            &edges,
            &incident,
            &[0.0; 4]
        )
        .is_err());
    }

    #[test]
    fn step_refuses_forged_incidence_before_evaluating_coordinates() {
        let cage = crate::geom::form_cage::build(
            crate::geom::form_cage::Primitive::Box,
            [2.0; 3],
            [1; 3],
            [0.0; 2],
            &[],
        )
        .unwrap();
        let (edges, incident) = incidence(&cage.faces, cage.points.len());
        let corners = vec![0.0; cage.points.len()];
        let evaluate = |faces: &[Vec<usize>], edges: &[StepEdge], incident: &[Vec<usize>]| {
            step_points(&cage.points, faces, edges, incident, &corners)
        };
        assert!(evaluate(&cage.faces, &edges, &incident).is_ok());
        let mut duplicate = incident.clone();
        let first = duplicate[0][0];
        duplicate[0].push(first);
        assert!(evaluate(&cage.faces, &edges, &duplicate).is_err());
        let mut missing = incident.clone();
        missing[0].pop();
        assert!(evaluate(&cage.faces, &edges, &missing).is_err());
        let mut repeated = incident.clone();
        repeated[0][1] = repeated[0][0];
        assert!(evaluate(&cage.faces, &edges, &repeated).is_err());
        let mut wrong_owner = edges.clone();
        let old = wrong_owner[0].faces[0].unwrap();
        wrong_owner[0].faces[0] = Some((old + 2) % cage.faces.len());
        assert!(evaluate(&cage.faces, &wrong_owner, &incident).is_err());
        let mut wrong_direction = cage.faces.clone();
        wrong_direction[0].reverse();
        assert!(evaluate(&wrong_direction, &edges, &incident).is_err());
        let mut duplicate_edge = edges.clone();
        duplicate_edge[1] = duplicate_edge[0];
        assert!(evaluate(&cage.faces, &duplicate_edge, &incident).is_err());
        let mut disconnected = crate::geom::form_cage::CageGeometry {
            points: cage.points.clone(),
            faces: cage.faces.clone(),
        };
        let offset = disconnected.points.len() - 1;
        disconnected
            .points
            .extend(cage.points.iter().skip(1).copied());
        disconnected.faces.extend(cage.faces.iter().map(|face| {
            face.iter()
                .map(|&id| if id == 0 { 0 } else { id + offset })
                .collect()
        }));
        let (separate_edges, separate_incident) =
            incidence(&disconnected.faces, disconnected.points.len());
        assert!(step_points(
            &disconnected.points,
            &disconnected.faces,
            &separate_edges,
            &separate_incident,
            &vec![0.0; disconnected.points.len()]
        )
        .is_err());
        let mut reversed_incident = incident.clone();
        for row in &mut reversed_incident {
            row.reverse();
        }
        assert!(
            evaluate(&cage.faces, &edges, &reversed_incident).is_ok(),
            "valid reduction order is retained"
        );
    }

    #[test]
    fn closed_cube_step_uses_smooth_and_fractional_two_crease_masks() {
        let cage = crate::geom::form_cage::build(
            crate::geom::form_cage::Primitive::Box,
            [2.0; 3],
            [1; 3],
            [0.0; 2],
            &[],
        )
        .unwrap();
        let (mut edges, incident) = incidence(&cage.faces, cage.points.len());
        let result = step_points(
            &cage.points,
            &cage.faces,
            &edges,
            &incident,
            &vec![0.0; cage.points.len()],
        )
        .unwrap();
        for (&source, actual) in cage.points.iter().zip(&result) {
            assert!(actual.distance(source * (5.0 / 9.0)) < 1e-14);
        }
        edges[incident[0][0]].sharpness = 0.25;
        edges[incident[0][1]].sharpness = 0.75;
        let fractional = step_points(
            &cage.points,
            &cage.faces,
            &edges,
            &incident,
            &vec![0.0; cage.points.len()],
        )
        .unwrap();
        assert!(fractional[0].distance(Vec3::new(-47.0 / 72.0, -47.0 / 72.0, 7.0 / 9.0)) < 1e-14);
    }

    #[test]
    fn ordered_centroids_and_area_normals_keep_degenerate_display_fallback() {
        assert_eq!(
            centroid([Vec3::X * 1e16, Vec3::X, -Vec3::X * 1e16].into_iter()).unwrap(),
            Vec3::ZERO
        );
        assert!(centroid([].into_iter()).is_err());
        assert!(centroid([Vec3::new(f64::NAN, 0.0, 0.0)].into_iter()).is_err());
        let points = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        let normals = vertex_normals(&points, &[[0, 1, 2], [0, 2, 3]]).unwrap();
        assert!(normals[0].distance((Vec3::X + Vec3::Z) / 2.0_f64.sqrt()) < 1e-14);
        assert_eq!(
            vertex_normals(&points, &[[0, 0, 0]]).unwrap(),
            vec![Vec3::Z; 4]
        );
        assert!(vertex_normals(&points, &[[0, 1, u32::MAX]]).is_err());
        assert!(!extrusion_delta(Vec3::ZERO));
        assert!(!extrusion_delta(Vec3::new(f64::NAN, 0.0, 0.0)));
        assert!(extrusion_delta(Vec3::Z));
    }

    #[test]
    fn trim_wall_checks_all_geometry_before_returning_directed_strips() {
        let base = [Vec3::ZERO, Vec3::X, Vec3::X * 2.0];
        let wall = trim_wall(&base, [Vec3::ZERO, Vec3::X * 2.0], Vec3::Z).unwrap();
        assert_eq!(
            wall.top,
            vec![Vec3::Z, Vec3::X + Vec3::Z, Vec3::X * 2.0 + Vec3::Z]
        );
        assert_eq!(wall.controls, [Vec3::Z, Vec3::X * 2.0 + Vec3::Z]);
        assert!(wall
            .normals
            .iter()
            .all(|normal| normal.distance(Vec3::Y) < 1e-12));
        assert!(trim_wall(&base, [Vec3::ZERO, Vec3::X], Vec3::X).is_err());
        assert!(trim_wall(&base, [Vec3::ZERO, Vec3::new(100_000.0, 0.0, 0.0)], Vec3::X).is_err());
        assert!(move_trim_wall(Vec3::Z, -Vec3::Z).is_err());
    }

    #[test]
    fn regular_planar_net_converts_to_uniform_bezier_coordinates() {
        let net = std::array::from_fn(|i| Vec3::new((i % 4) as f64, (i / 4) as f64, 5.0));
        for (i, p) in regular_bezier(net).into_iter().enumerate() {
            let expected = Vec3::new(1.0 + (i % 4) as f64 / 3.0, 1.0 + (i / 4) as f64 / 3.0, 5.0);
            assert!(p.distance(expected) < 1e-14);
        }
        assert_eq!(
            mirror_tangent(Vec3::new(6.0, 2.0, -5.0), 0),
            Some(Vec3::new(0.0, 2.0, -5.0))
        );
        assert_eq!(mirror_tangent(Vec3::X, 0), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
