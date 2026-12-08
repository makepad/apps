
    use super::*;

    #[test]
    fn a_spatial_arc_keeps_its_plane_and_chooses_the_side_through_the_middle_point() {
        let (a, b, c) = ([7., 3., 1.], [7., 1., 3.], [7., -1., 1.]);
        let points = spatial_arc_through(a, b, c, 20);
        assert_eq!((points.first(), points.last()), (Some(&a), Some(&c)));
        assert_eq!(points.len(), 11);
        assert!((Vec3::from(points[5]) - b.into()).length() < 1e-12);
        for [x, y, z] in points {
            assert!((x - 7.).abs() < 1e-12);
            assert!((det::hypot(y - 1., z - 1.) - 2.).abs() < 1e-12 && z >= 1. - 1e-12);
        }
        let line = [[1., 2., 3.], [2., 4., 6.], [3., 6., 9.]];
        assert_eq!(spatial_arc_through(line[0], line[1], line[2], 20), line);
    }

    #[test]
    fn nested_frames_keep_mirrored_sweep_points_and_refuse_shear() {
        let inner = Placement {
            origin: [4., -1., 5.],
            ..Placement::default()
        };
        let outer = Placement {
            origin: [8., 0., 3.],
            x_axis: [0., 1., 0.],
            ..Placement::default()
        };
        let map = mapped_axes(None, None, None, [2., -3., 5.]);
        let frame = Frame::mapped(outer.clone(), Some((map, [1., 2., 0.])), inner.clone());
        assert!(frame.as_placement().is_none());
        let image = frame
            .sweep(&Placement::default(), [0., 0., 1.], 4.)
            .unwrap();
        let profile = image.ring(vec![[3., 2.]]);
        let [x, y] = profile[0];
        assert_eq!(
            image.placement.transform_point([x, y, image.depth]),
            frame.point([3., 2., 4.])
        );
        let shear = [[1., 0., 0.], [0.2, 1., 0.], [0., 0., 1.]];
        let sheared = Frame::mapped(outer, Some((shear, [0.; 3])), inner);
        assert!(sheared
            .sweep(&Placement::default(), [0., 0., 1.], 4.)
            .is_none());
    }

    #[test]
    fn a_triangle_prism_needs_two_planar_ends_and_matching_volume() {
        let points = [
            [0., 0., 0.],
            [2., 0., 0.],
            [0., 3., 0.],
            [0., 0., 4.],
            [2., 0., 4.],
            [0., 3., 4.],
        ];
        let faces = [
            [0, 2, 1],
            [3, 4, 5],
            [0, 1, 4],
            [0, 4, 3],
            [1, 2, 5],
            [1, 5, 4],
            [2, 0, 3],
            [2, 3, 5],
        ];
        let prism = prism_from_faces(&points, &faces, 12.).unwrap();
        assert_eq!(prism.depth, 4.);
        assert_eq!(prism.section.len(), 3);
        assert!(prism_from_faces(&points, &faces, 8.).is_none());
        let mut malformed = faces;
        malformed[0][1] = 15;
        assert!(prism_from_faces(&points, &malformed, 12.).is_none());
    }

    #[test]
    fn a_bounded_half_space_uses_the_plane_to_trim_the_prism_end() {
        let plane = Placement {
            origin: [0., 0., 7.],
            ..Placement::default()
        };
        let boundary = rectangle_ring(2., 6., 0.);
        let bounds = ([0., 0., 5.], [1., 1., 9.]);
        let (p, needs_clip) = HalfSpacePlane::from_plane(&plane, true)
            .bounded_prism(&Placement::default(), &boundary, bounds, 1.)
            .unwrap();
        assert!(!needs_clip);
        assert_eq!(p.placement.origin, [0., 0., 4.]);
        assert_eq!(p.depth, 3.);
        assert!(HalfSpacePlane::from_plane(&plane, false)
            .slab(([0.; 3], [1.; 3]), false, 1.)
            .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
