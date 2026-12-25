
    use super::*;

    const XY: Axes = [[1.0, 2.0, 3.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

    #[test]
    fn a_point_is_off_a_cylinder_face_by_its_radius_gap_and_its_overrun() {
        let (o, z) = (Vec3::from([0.0, 0.0, 1.0]), Vec3::from([0.0, 0.0, 1.0]));
        // On the face: radius 2, within 0..3 along the axis.
        assert_eq!(
            off_cylinder_face(o, z, 2.0, [0.0, 3.0], Vec3::from([2.0, 0.0, 2.0])),
            0.0
        );
        // 1 outside the cylinder and 1 past the far end.
        assert_eq!(
            off_cylinder_face(o, z, 2.0, [0.0, 3.0], Vec3::from([0.0, 3.0, 5.0])),
            2.0
        );
        // On the axis: off by the radius, before the near end by 0.5.
        assert_eq!(
            off_cylinder_face(o, z, 2.0, [0.0, 3.0], Vec3::from([0.0, 0.0, 0.5])),
            2.5
        );
    }

    #[test]
    fn planes_face_out_of_the_material() {
        let Some(Surf::Plane { n, d }) =
            Surf::plane([0.0, 0.0, 5.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0], false)
        else {
            panic!("a plane")
        };
        assert_eq!((<[f64; 3]>::from(n), d), ([0.0, 0.0, -1.0], -5.0));
        // The plane z = 5 through three of its points, facing up: the same plane as from its axes.
        let through = Surf::plane_through([0.0, 0.0, 5.0], [1.0, 0.0, 5.0], [0.0, 1.0, 5.0], true)
            .expect("three points");
        assert!(through.same(
            &Surf::plane([7.0, 8.0, 5.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], true).expect("a plane"),
            1e-12
        ));
        assert!(Surf::plane([0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0], true).is_none());
    }

    #[test]
    fn a_cone_has_its_apex_where_the_radius_runs_out() {
        // Radius 1 at the origin, opening at 45 degrees: the apex is 1 below the origin.
        let Some(Surf::Cone { v, a, half, .. }) =
            Surf::cone(XY, 1.0, std::f64::consts::FRAC_PI_4, true)
        else {
            panic!("a cone")
        };
        assert!(
            dist(v, Vec3::from([1.0, 2.0, 2.0])) < 1e-12 && <[f64; 3]>::from(a) == [0.0, 0.0, 1.0]
        );
        assert_eq!(half, std::f64::consts::FRAC_PI_4);
        // Narrowing along z: the axis turns over and the half-angle is its size.
        let Some(Surf::Cone { a, half, .. }) =
            Surf::cone(XY, 1.0, -std::f64::consts::FRAC_PI_4, true)
        else {
            panic!("a cone")
        };
        assert_eq!(
            (<[f64; 3]>::from(a), half),
            ([0.0, 0.0, -1.0], std::f64::consts::FRAC_PI_4)
        );
    }

    #[test]
    fn same_surfaces_need_the_same_outward_side() {
        let c = Surf::cylinder(XY, 2.0, true).expect("a cylinder");
        // The same axis, from another point on it and running the other way.
        let moved = Surf::cylinder(
            [[1.0, 2.0, -7.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
            2.0,
            true,
        )
        .expect("a cylinder");
        assert!(c.same(&moved, 1e-9));
        assert!(!c.same(&Surf::cylinder(XY, 2.0, false).expect("a cylinder"), 1e-9));
        assert!(
            Surf::sphere([0.0; 3], 1.0, true)
                .same(&Surf::sphere([0.0; 3], 1.0 + 1e-12, true), 1e-9)
        );
        assert!(!Surf::sphere([0.0; 3], 1.0, true).same(&c, 1e-9));
        let t = Surf::torus(XY, 5.0, 1.0, true).expect("a torus");
        assert!(t.same(&t, 1e-9));
        assert!(!t.same(
            &Surf::torus(XY, 5.0 + 1e-3, 1.0, true).expect("a torus"),
            1e-9
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
