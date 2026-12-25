
    use super::*;

    fn box_corners() -> [[f64; 3]; 8] {
        std::array::from_fn(|m| std::array::from_fn(|axis| f64::from(((m >> axis) & 1) as u8)))
    }

    fn outward_box() -> [[u32; 3]; 12] {
        [
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
        ]
    }

    #[test]
    fn exact_front_indices_survive_input_order_and_duplicate_positions() {
        let corners = box_corners();
        let triangles = outward_box();
        assert_eq!(
            certify_box_front(corners, &triangles, [0.; 3], [1.; 3], 2e-6, Axis3::Y),
            Ok([4, 5])
        );
        let reversed = std::array::from_fn::<_, 12, _>(|i| triangles[11 - i].map(|j| j + 8));
        assert_eq!(
            certify_box_front(
                corners.into_iter().chain(corners),
                &reversed,
                [0.; 3],
                [1.; 3],
                2e-6,
                Axis3::Y
            ),
            Ok([6, 7])
        );
    }

    #[test]
    fn refuses_bad_winding_and_corner_coverage() {
        let mut triangles = outward_box();
        triangles[0].swap(1, 2);
        let test =
            |t: &[[u32; 3]]| certify_box_front(box_corners(), t, [0.; 3], [1.; 3], 2e-6, Axis3::X);
        assert_eq!(test(&triangles), Err(BoxCertificateError::InwardFace));
        triangles[0] = triangles[1];
        assert_eq!(test(&triangles), Err(BoxCertificateError::IncompleteFace));
        triangles[0] = [4, 6, 2];
        assert_eq!(test(&triangles), Err(BoxCertificateError::NotDiagonal));
        let mut corners = box_corners();
        corners[0][0] = f64::NAN;
        assert_eq!(
            certify_box_front(corners, &outward_box(), [0.; 3], [1.; 3], 2e-6, Axis3::X),
            Err(BoxCertificateError::InvalidCorner)
        );
    }

    #[test]
    fn cap_refuses_ambiguous_faces_wrong_winding_and_mixed_face_ownership() {
        let points = [
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 1., 1.],
        ];
        let at = |i: u32| points.get(i as usize).copied().ok_or(i);
        let tolerance = PlanarCapTolerance {
            min_double_area: 1e-10,
            min_alignment: 0.99999,
            plane_distance: 2e-5,
            edge_slack: 1e-5,
        };
        let cap = PlanarCap::new([0.5, 0.5, 0.], [0., 0., 1.], tolerance);
        let triangles = [[0, 1, 2], [0, 2, 3]];
        assert_eq!(cap.certify_indexed_face(&triangles, &[7, 7], 2, at), Ok(7));
        assert_eq!(
            cap.certify_indexed_face(&triangles, &[7, 8], 2, at),
            Err(PlanarCapError::AmbiguousFace)
        );
        assert_eq!(
            cap.certify_indexed_face(&[[0, 2, 1]], &[7], 2, at),
            Err(PlanarCapError::CenterOutside)
        );
        assert_eq!(
            cap.certify_indexed_face(&[[0, 1, 2], [0, 2, 4]], &[7, 7], 2, at),
            Err(PlanarCapError::NonCapTriangle(1))
        );
        assert_eq!(
            cap.certify_indexed_face(&[[0, 1, 9]], &[7], 2, at),
            Err(PlanarCapError::Vertex(9))
        );
        assert_eq!(
            cap.certify_indexed_face(&triangles, &[7, 7], 1, at),
            Err(PlanarCapError::InvalidFaceLabels)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
