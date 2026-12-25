
    use super::*;

    /// A cylinder r 5, h 10 about +z from the origin: its two rims are circles of radius 5 about
    /// the z axis at z = 0 and z = 10; its seam is no circle.
    #[test]
    fn a_cylinder_rims_are_circles_about_its_axis() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0)
            .unwrap();
        let mut heights = Vec::new();
        let mut others = 0;
        for e in b.edge_list().iter().copied() {
            match edge_circle(&k, &b, e).unwrap() {
                Some(c) => {
                    assert!((c.radius - 5.0).abs() < 1e-9, "{c:?}");
                    assert!(c.center.x.abs() < 1e-9 && c.center.y.abs() < 1e-9, "{c:?}");
                    assert!((c.axis.z.abs() - 1.0).abs() < 1e-9, "{c:?}");
                    heights.push(c.center.z);
                }
                None => others += 1,
            }
        }
        heights.sort_by(f64::total_cmp);
        assert_eq!(heights.len(), 2, "{heights:?}");
        assert!(
            heights[0].abs() < 1e-9 && (heights[1] - 10.0).abs() < 1e-9,
            "{heights:?}"
        );
        assert_eq!(others, b.edge_list().len() - 2);
    }

    /// A rim on a cap leans with the cap's normal whichever way the axis is given; a rim between
    /// two walls (normals square to the axis) leans neither way; a cone's normal leans part way.
    #[test]
    fn a_circle_axis_points_out_of_its_cap() {
        let (up, down) = (Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -1.0));
        let wall = (Vec3::new(1.0, 0.0, 0.0), 1e-15);
        assert_eq!(
            axis_out_of_material(up, &[(up, 1e-15), wall]).unwrap(),
            Some(up)
        );
        assert_eq!(
            axis_out_of_material(down * 3.0, &[(up, 1e-15), wall]).unwrap(),
            Some(up)
        );
        assert_eq!(
            axis_out_of_material(up, &[(down, 1e-15), wall]).unwrap(),
            Some(down)
        );
        assert_eq!(
            axis_out_of_material(up, &[wall, (Vec3::new(-1.0, 0.0, 0.0), 1e-15)]).unwrap(),
            None
        );
        let cone = (Vec3::new(0.6, 0.0, 0.8), 1e-15);
        assert_eq!(axis_out_of_material(down, &[cone, wall]).unwrap(), Some(up));
        assert!(axis_out_of_material(Vec3::ZERO, &[wall]).is_err());
        assert!(axis_out_of_material(up, &[(Vec3::new(f64::NAN, 0.0, 0.0), 0.0)]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
