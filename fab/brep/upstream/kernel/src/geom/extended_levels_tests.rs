
    use super::*;

    const O: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    const X: Vec3 = Vec3 {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    const Y: Vec3 = Vec3 {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    const Z: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    /// From the XY plane (normal Z), the line over (3, 0) meets a Z-perpendicular plane at
    /// height 7 at 7, a cylinder along Y of radius 5 at +-4, a sphere of radius 5 at +-4, and a
    /// torus centred 2 up with radii 6 and 1 over the whole span 2 -+ 7.
    #[test]
    fn a_line_up_from_a_point_meets_each_surface_where_its_equation_says() {
        let p = [Vec3 {
            x: 3.0,
            y: 0.0,
            z: 0.0,
        }];
        let at = |s: Carried| extended_levels(&s, O, X, Y, &p).unwrap_or_default();
        assert_eq!(
            at(Carried::Plane {
                point: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 7.0
                },
                normal: Z
            }),
            vec![7.0]
        );
        assert_eq!(
            at(Carried::Cylinder {
                origin: O,
                axis: Y,
                radius: 5.0
            }),
            vec![-4.0, 4.0]
        );
        assert_eq!(
            at(Carried::Sphere {
                center: O,
                radius: 5.0
            }),
            vec![-4.0, 4.0]
        );
        assert_eq!(
            at(Carried::Torus {
                center: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 2.0
                },
                major: 6.0,
                minor: 1.0
            }),
            vec![-5.0, 9.0]
        );
        // A line far from a sphere centre still gets both of its meetings, and a plane that is
        // nearly but not exactly along the line is still met.
        let far = [Vec3 {
            x: 3.0,
            y: 0.0,
            z: 0.0,
        }];
        let tall = Vec3 {
            x: 0.0,
            y: 0.0,
            z: 2_000_000.0,
        };
        let mut hit = extended_levels(
            &Carried::Sphere {
                center: tall,
                radius: 5.0,
            },
            O,
            X,
            Y,
            &far,
        )
        .unwrap_or_default();
        hit.sort_by(f64::total_cmp);
        assert_eq!(hit.len(), 2);
        assert!(
            (hit[0] - 1_999_996.0).abs() < 1e-6 && (hit[1] - 2_000_004.0).abs() < 1e-6,
            "{hit:?}"
        );
        let slant = Vec3 {
            x: 1.0,
            y: 0.0,
            z: 1e-10,
        }
        .unitize()
        .unwrap_or(X);
        let met = extended_levels(
            &Carried::Plane {
                point: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                },
                normal: slant,
            },
            O,
            X,
            Y,
            &[O],
        )
        .unwrap_or_default();
        assert_eq!(met.len(), 1);
        assert!((met[0] - 1.0).abs() < 1e-6, "{met:?}");
        // A plane the line runs along has no meeting, and axes that span no plane give none.
        assert!(at(Carried::Plane {
            point: O,
            normal: X
        })
        .is_empty());
        assert!(extended_levels(
            &Carried::Sphere {
                center: O,
                radius: 1.0
            },
            O,
            X,
            X,
            &p
        )
        .is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
