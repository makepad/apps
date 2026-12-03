
    use super::*;

    fn pt(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    #[test]
    fn synthetic_rotated_translated_scan_aligns_to_world_and_target_frames() {
        // Construct a synthetic rotated + translated scan frame in world coordinates.
        let z = Vec3::new(1.0, 2.0, 3.0).unitize().unwrap();
        let x = project_direction_onto_plane(Vec3::new(0.0, 1.0, -0.5), z, 1e-6).unwrap();
        let y = z.cross(x).unitize().unwrap();
        let o = pt(125.5, -42.25, 88.0);
        let true_frame = Frame3D {
            origin: o,
            x_axis: x,
            y_axis: y,
            z_axis: z,
        };

        // Four coplanar samples on a smaller functional face (not necessarily centered at o).
        let samples = [
            true_frame.to_world(pt(10.0, 5.0, 0.0)),
            true_frame.to_world(pt(30.0, 5.0, 0.0)),
            true_frame.to_world(pt(30.0, 20.0, 0.0)),
            true_frame.to_world(pt(10.0, 20.0, 0.0)),
        ];
        let dir_from = true_frame.to_world(pt(2.0, -4.0, 3.5)); // off-plane points!
        let dir_to = true_frame.to_world(pt(17.0, -4.0, -1.2));
        let raw_origin = true_frame.to_world(pt(0.0, 0.0, 4.25)); // off-plane by 4.25 mm

        let plane = fit_plane(&samples, 1e-6).unwrap();
        assert!(plane.is_planar);
        assert!(plane.rms_residual < 1e-12);
        assert!(plane.max_abs_residual < 1e-12);

        // Pick flip_normal if PCA normal happened to point opposite to +z.
        let flip_n = plane.normal.dot(z) < 0.0;
        let dir =
            project_points_direction_onto_plane(dir_from, dir_to, plane.normal, 1e-6).unwrap();
        let (src, proj_origin) =
            Frame3D::from_plane_direction_origin(&plane, dir, raw_origin, flip_n, false, 1e-6)
                .unwrap();
        assert!((proj_origin.off_plane_distance - 4.25).abs() < 1e-12);
        assert!(proj_origin.projected_origin.distance(o) < 1e-12);

        let align = rigid_alignment(src, Frame3D::world()).unwrap();
        assert!((align.determinant - 1.0).abs() < 1e-12);
        assert!(align.orthogonality_error < 1e-12);

        // Verify origin, plane samples, direction, normal, and pairwise distances.
        let aligned_o = apply_column_major_point(&align.column_major, proj_origin.projected_origin);
        assert!(aligned_o.distance(Point3::new(0.0, 0.0, 0.0)) < 1e-11);
        let aligned_n = apply_column_major_vec(&align.column_major, src.z_axis);
        assert!(aligned_n.distance(Vec3::new(0.0, 0.0, 1.0)) < 1e-12);
        let aligned_x = apply_column_major_vec(&align.column_major, src.x_axis);
        assert!(aligned_x.distance(Vec3::new(1.0, 0.0, 0.0)) < 1e-12);

        let moved: Vec<Point3> = samples
            .iter()
            .map(|&p| apply_column_major_point(&align.column_major, p))
            .collect();
        for &p in &moved {
            assert!(
                p.z.abs() < 1e-11,
                "aligned sample should lie on Z=0, got {p:?}"
            );
        }
        for i in 0..samples.len() {
            for j in (i + 1)..samples.len() {
                let d0 = samples[i].distance(samples[j]);
                let d1 = moved[i].distance(moved[j]);
                assert!(
                    (d0 - d1).abs() < 1e-11,
                    "pairwise distance changed: {d0} vs {d1}"
                );
            }
        }
    }

    #[test]
    fn noisy_samples_report_exact_rms_and_max_abs_residuals_and_not_planar() {
        // Symmetric +/- noise so signed max would differ if asymmetric; include an asymmetric
        // negative outlier (-0.5) larger in magnitude than any positive outlier (+0.2).
        let samples = [
            pt(-10.0, -10.0, 0.1),
            pt(10.0, -10.0, -0.1),
            pt(10.0, 10.0, 0.1),
            pt(-10.0, 10.0, -0.1),
            pt(0.0, 0.0, -0.5),
            pt(0.0, 0.0, 0.2),
            pt(5.0, -5.0, 0.15),
            pt(-5.0, 5.0, 0.15),
        ];
        let fit = fit_plane(&samples, 1e-3).unwrap();
        assert!(!fit.is_planar, "noisy set must not be labelled planar");
        // Verify directly against the returned plane normal & origin.
        let mut expected_max = 0.0_f64;
        let mut expected_sum_sq = 0.0_f64;
        for &p in &samples {
            let d = fit.normal.dot(p - fit.origin).abs();
            expected_max = expected_max.max(d);
            expected_sum_sq += d * d;
        }
        let expected_rms = (expected_sum_sq / (samples.len() as f64)).sqrt();
        assert!((fit.max_abs_residual - expected_max).abs() < 1e-12);
        assert!((fit.rms_residual - expected_rms).abs() < 1e-12);
        assert!(
            fit.max_abs_residual > 0.4,
            "negative outlier must be counted in max_abs_residual"
        );
    }

    #[test]
    fn all_axis_reversals_remain_right_handed_det_plus_one() {
        let plane = plane_from_origin_normal(pt(1.0, 2.0, 3.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
        for flip_n in [false, true] {
            for flip_d in [false, true] {
                let (src, _) = Frame3D::from_plane_direction_origin(
                    &plane,
                    Vec3::new(1.0, 0.0, 0.0),
                    pt(1.0, 2.0, 3.0),
                    flip_n,
                    flip_d,
                    1e-6,
                )
                .unwrap();
                assert!((src.determinant() - 1.0).abs() < 1e-12);
                let align = rigid_alignment(src, Frame3D::world()).unwrap();
                assert!((align.determinant - 1.0).abs() < 1e-12);
                assert!(align.orthogonality_error < 1e-12);
            }
        }
    }

    #[test]
    fn degenerate_and_hostile_inputs_are_rejected() {
        // Too few points
        assert!(fit_plane(&[pt(0.0, 0.0, 0.0), pt(1.0, 0.0, 0.0)], 1e-6).is_err());
        // Coincident points
        assert!(fit_plane(&[pt(1.0, 1.0, 1.0); 4], 1e-6).is_err());
        // Collinear points
        assert!(fit_plane(
            &[pt(0.0, 0.0, 0.0), pt(5.0, 0.0, 0.0), pt(10.0, 0.0, 0.0)],
            1e-6
        )
        .is_err());
        // NaN coordinate
        assert!(fit_plane(
            &[pt(0.0, 0.0, 0.0), pt(1.0, 0.0, 0.0), pt(0.0, f64::NAN, 0.0)],
            1e-6
        )
        .is_err());
        // Coincident direction points
        assert!(project_points_direction_onto_plane(
            pt(1.0, 2.0, 3.0),
            pt(1.0, 2.0, 3.0),
            Vec3::new(0.0, 0.0, 1.0),
            1e-6
        )
        .is_err());
        // Direction normal to plane
        assert!(project_direction_onto_plane(
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, 1.0),
            1e-6
        )
        .is_err());
    }

    #[test]
    fn composes_existing_cloud_placement_correctly() {
        // Existing cloud transform: translate by (10, 20, 30) and rotate 90° around Z.
        let existing = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 30.0, 1.0],
        ];
        // A point in cloud-local coordinates, mapped to world by `existing`.
        let local_o = pt(5.0, 0.0, 0.0);
        let world_o = apply_column_major_point(&existing, local_o); // (10, 25, 30)
        let plane = plane_from_origin_normal(world_o, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let (src, _) = Frame3D::from_plane_direction_origin(
            &plane,
            Vec3::new(0.0, 1.0, 0.0),
            world_o,
            false,
            false,
            1e-6,
        )
        .unwrap();
        let align = rigid_alignment(src, Frame3D::world()).unwrap();
        let composed = compose_column_major(&align.column_major, &existing);

        // Applying `composed` directly to `local_o` must land at world origin (0, 0, 0).
        let final_o = apply_column_major_point(&composed, local_o);
        assert!(
            final_o.distance(Point3::new(0.0, 0.0, 0.0)) < 1e-12,
            "got {final_o:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
