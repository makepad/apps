
    use super::*;
    use crate::Error;

    #[test]
    fn large_distance_tolerance_does_not_reject_normalized_direction() {
        let sol = solve_alignment(
            PlaneInput::Explicit {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            DirectionInput::Vector([50.0, 0.0, 0.0]),
            [0.0, 0.0, 0.0],
            false,
            false,
            Frame3D::world(),
            2.0,
        )
        .expect("tolerance=2.0 must not reject valid direction [50,0,0] after normalization");
        assert!((sol.determinant - 1.0).abs() < 1e-12);
        assert!(sol.orthogonality_error < 1e-12);
    }

    #[test]
    fn solve_alignment_fits_plane_projects_origin_and_keeps_det_plus_one() {
        let pts = [
            [10.0, 20.0, 5.0],
            [30.0, 20.0, 5.0],
            [30.0, 40.0, 5.0],
            [10.0, 40.0, 5.0],
        ];
        let sol = solve_alignment(
            PlaneInput::Points(&pts),
            DirectionInput::Points {
                from: [10.0, 20.0, 8.0],
                to: [10.0, 35.0, 3.0],
            },
            [10.0, 20.0, 9.0],
            false,
            false,
            Frame3D::world(),
            DEFAULT_TOL,
        )
        .unwrap();
        assert!(sol.plane.is_planar);
        assert!(sol.plane.rms_residual < 1e-12);
        assert!(sol.plane.max_abs_residual < 1e-12);
        assert!((sol.origin.off_plane_distance - 4.0).abs() < 1e-12);
        assert!((sol.determinant - 1.0).abs() < 1e-12);
        assert!(sol.orthogonality_error < 1e-12);
    }

    #[test]
    fn solve_alignment_rejects_degenerate_inputs_with_refused_reason() {
        let col = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        let err = solve_alignment(
            PlaneInput::Points(&col),
            DirectionInput::Vector([0.0, 1.0, 0.0]),
            [0.0, 0.0, 0.0],
            false,
            false,
            Frame3D::world(),
            DEFAULT_TOL,
        )
        .unwrap_err();
        assert!(matches!(err, Error::Refused { .. }), "got {err:?}");

        let err2 = solve_alignment(
            PlaneInput::Explicit {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            DirectionInput::Vector([0.0, 0.0, 10.0]),
            [0.0, 0.0, 0.0],
            false,
            false,
            Frame3D::world(),
            DEFAULT_TOL,
        )
        .unwrap_err();
        assert!(matches!(err2, Error::Refused { .. }), "got {err2:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
