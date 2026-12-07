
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

    /// A torus about Z with R 20 and r 6, its centre at the origin: the line up from over (20, 0) meets
    /// the tube at 6 and -6; over (20, 7), at radius sqrt(449), the tube's top is
    /// sqrt(36 - (sqrt(449) - 20)^2); over the axis there is no meeting, and a horizontal line along X
    /// at height 3 through the tube's middle at (20, 0) meets it at 20 -+ sqrt(36 - 9) and
    /// -20 -+ sqrt(27) from its start at the origin.
    #[test]
    fn a_line_meets_a_torus_where_the_tube_is() {
        let torus = Carried::TorusAbout {
            center: O,
            axis: Z,
            major: 20.0,
            minor: 6.0,
        };
        let over = |x: f64, y: f64, z: f64, plane: (Vec3, Vec3)| {
            let mut v = extended_levels(&torus, O, plane.0, plane.1, &[Vec3 { x, y, z }])
                .unwrap_or_default();
            v.sort_by(f64::total_cmp);
            v
        };
        let up = over(20.0, 0.0, 0.0, (X, Y));
        assert!(
            up.len() == 2 && (up[0] + 6.0).abs() < 1e-9 && (up[1] - 6.0).abs() < 1e-9,
            "{up:?}"
        );
        let radius = 449.0_f64.sqrt();
        let top = (36.0 - (radius - 20.0) * (radius - 20.0)).sqrt();
        let moved = over(20.0, 7.0, 0.0, (X, Y));
        assert!(
            moved.len() == 2 && (moved[0] + top).abs() < 1e-9 && (moved[1] - top).abs() < 1e-9,
            "{moved:?}"
        );
        assert!(over(0.0, 0.0, 0.0, (X, Y)).is_empty());
        // Along X (the plane's normal), from (0, 0, 3): the tube spans 20 +- sqrt(27) and -20 +- sqrt(27).
        let across = over(0.0, 0.0, 3.0, (Y, Z));
        let reach = 27.0_f64.sqrt();
        let want = [-20.0 - reach, -20.0 + reach, 20.0 - reach, 20.0 + reach];
        assert!(
            across.len() == 4 && across.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
            "{across:?}"
        );
        // Along X at the height of the tube's top, 6: it only touches the tube, at x = -20 and 20.
        let touch = over(0.0, 0.0, 6.0, (Y, Z));
        assert!(
            touch.len() == 2 && (touch[0] + 20.0).abs() < 1e-6 && (touch[1] - 20.0).abs() < 1e-6,
            "{touch:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
