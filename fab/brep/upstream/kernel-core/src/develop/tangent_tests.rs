
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::math::HALF_PI;

    /// The point of space the flat point `p` of a laid surface folds to, on its neutral surface.
    fn fold(l: &Laid, p: [f64; 2]) -> [f64; 3] {
        let chart = Chart::of(&l.surface, l.depth).unwrap();
        let c = mirror(l.placement.inverse().point(Vec2::from_array(p)), l.mirrored);
        let uv = chart.param(c, 0.0).unwrap();
        chart.lift(uv, l.depth).unwrap().to_array()
    }

    fn near(a: [f64; 3], b: [f64; 3]) {
        assert!(
            a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-12),
            "{a:?} != {b:?}"
        );
    }

    fn floor() -> Laid {
        Laid {
            surface: Surface::Plane {
                origin: [0.0, 0.0, 0.0],
                u_axis: [1.0, 0.0, 0.0],
                v_axis: [0.0, 1.0, 0.0],
            },
            depth: 0.5,
            placement: Rigid2::IDENTITY,
            mirrored: false,
        }
    }

    fn next_plane(l: &Laid, line: [[f64; 2]; 2]) -> Laid {
        let chart = Chart::of(&l.surface, l.depth).unwrap();
        let line = line.map(Vec2::from_array);
        tangent_plane(&chart, &l.placement, l.mirrored, line, 0.0).unwrap()
    }

    fn next_cylinder(l: &Laid, line: [[f64; 2]; 2], radius: f64, side: AxisSide) -> Laid {
        let chart = Chart::of(&l.surface, l.depth).unwrap();
        let line = line.map(Vec2::from_array);
        tangent_cylinder(&chart, &l.placement, l.mirrored, line, 0.0, radius, side).unwrap()
    }

    /// The plane tangent to a plane along any line is the plane itself: every flat point folds alike.
    #[test]
    fn a_plane_tangent_to_a_plane_folds_as_it() {
        let p = floor();
        let t = next_plane(&p, [[1.0, 0.0], [3.0, 2.0]]);
        assert!(!t.mirrored);
        for q in [[1.0, 0.0], [4.0, -2.0], [-3.0, 7.5]] {
            near(fold(&t, q), fold(&p, q));
        }
    }

    /// A cylinder of radius 2 under a plane along x = 1, at depth 0.5: the flat past the line rolls
    /// down round the axis (1, y, -2) at the neutral radius 2.5.
    #[test]
    fn a_cylinder_below_a_plane_rolls_the_flat_down() {
        let k = next_cylinder(&floor(), [[1.0, 0.0], [1.0, 2.0]], 2.0, AxisSide::Minus);
        assert!(!k.mirrored);
        assert_eq!(k.depth, 0.5);
        near(fold(&k, [1.0, 3.0]), [1.0, 3.0, 0.5]);
        near(fold(&k, [1.0 + 2.5 * HALF_PI, 3.0]), [3.5, 3.0, -2.0]);
        let t = 0.3;
        let (s, c) = det::sin_cos(t);
        near(
            fold(&k, [1.0 + 2.5 * t, -4.0]),
            [1.0 + 2.5 * s, -4.0, -2.0 + 2.5 * c],
        );
    }

    /// A cylinder above the plane is mirrored, at depth -0.5 along its outward normal: the flat
    /// rolls up round the axis (1, y, 2) at the neutral radius 1.5.
    #[test]
    fn a_cylinder_above_a_plane_is_mirrored_and_rolls_up() {
        let k = next_cylinder(&floor(), [[1.0, 0.0], [1.0, 2.0]], 2.0, AxisSide::Plus);
        assert!(k.mirrored);
        assert_eq!(k.depth, -0.5);
        near(fold(&k, [1.0, 3.0]), [1.0, 3.0, 0.5]);
        near(fold(&k, [1.0 + 1.5 * HALF_PI, 3.0]), [2.5, 3.0, 2.0]);
    }

    /// Plane, quarter cylinder below, then the tangent plane at the bend's end: the flange runs
    /// straight down from (3.5, y, -2), both for a bend down and, mirrored, for a bend up.
    #[test]
    fn a_ninety_degree_bend_lays_its_flange_edge_to_edge() {
        let w = 1.0 + 2.5 * HALF_PI;
        let k = next_cylinder(&floor(), [[1.0, 0.0], [1.0, 2.0]], 2.0, AxisSide::Minus);
        let f = next_plane(&k, [[w, 0.0], [w, 2.0]]);
        assert!(!f.mirrored);
        near(fold(&f, [w, 1.0]), [3.5, 1.0, -2.0]);
        near(fold(&f, [w + 4.0, 1.0]), [3.5, 1.0, -6.0]);

        let w = 1.0 + 1.5 * HALF_PI;
        let k = next_cylinder(&floor(), [[1.0, 0.0], [1.0, 2.0]], 2.0, AxisSide::Plus);
        let f = next_plane(&k, [[w, 0.0], [w, 2.0]]);
        assert!(f.mirrored);
        near(fold(&f, [w + 4.0, 1.0]), [2.5, 1.0, 6.0]);
    }

    /// The tangent plane of a cylinder of radius 10 along its ruling at angle 0 is x = 10: the
    /// flat across the ruling runs along the cylinder's y.
    #[test]
    fn a_cylinder_tangent_plane_along_a_ruling() {
        let c = Laid {
            surface: Surface::Cylinder {
                frame: Frame {
                    origin: [0.0, 0.0, 0.0],
                    x_axis: [1.0, 0.0, 0.0],
                    y_axis: [0.0, 1.0, 0.0],
                },
                radius: 10.0,
            },
            depth: 0.0,
            placement: Rigid2::turn(0.7).then(&Rigid2::shifted(Vec2::new(3.0, -1.0))),
            mirrored: false,
        };
        let a = c.placement.point(Vec2::new(0.0, 0.0)).to_array();
        let b = c.placement.point(Vec2::new(0.0, 5.0)).to_array();
        let t = next_plane(&c, [a, b]);
        let q = c.placement.point(Vec2::new(-6.0, 2.0)).to_array();
        near(fold(&t, q), [10.0, -6.0, 2.0]);
    }

    /// A line across a cylinder's rulings is refused with its distance off the ruling.
    #[test]
    fn a_line_off_the_ruling_is_refused() {
        let c = Surface::Cylinder {
            frame: Frame {
                origin: [0.0, 0.0, 0.0],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radius: 10.0,
        };
        let chart = Chart::of(&c, 0.0).unwrap();
        let line = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 5.0)];
        let e = tangent_plane(&chart, &Rigid2::IDENTITY, false, line, 0.5).unwrap_err();
        match e.develop_failure() {
            Some(DevelopFailure::NotRuling { off, allowed }) => {
                assert_eq!(*off, 1.0);
                assert!(*allowed >= 0.5 && *allowed < 0.5 + 1e-12);
            }
            f => panic!("{f:?}"),
        }
        assert!(tangent_plane(&chart, &Rigid2::IDENTITY, false, line, 1.0).is_ok());
    }

    /// An S bend: up round (1, y, 2) at neutral radius 1.5 for a quarter, then off the mirrored
    /// bend round (5, y, 2) at neutral radius 2.5, which is not mirrored and rolls on upward.
    #[test]
    fn a_bend_off_a_mirrored_bend_rolls_on() {
        let up = next_cylinder(&floor(), [[1.0, 0.0], [1.0, 2.0]], 2.0, AxisSide::Plus);
        let w = 1.0 + 1.5 * HALF_PI;
        let k = next_cylinder(&up, [[w, 0.0], [w, 2.0]], 2.0, AxisSide::Minus);
        assert!(!k.mirrored);
        assert_eq!(k.depth, 0.5);
        near(fold(&k, [w, 1.0]), [2.5, 1.0, 2.0]);
        let t = 0.4;
        let (s, c) = det::sin_cos(t);
        near(
            fold(&k, [w + 2.5 * t, 1.0]),
            [5.0 - 2.5 * c, 1.0, 2.0 + 2.5 * s],
        );
        near(fold(&k, [w + 2.5 * HALF_PI, -3.0]), [5.0, -3.0, 4.5]);
    }

    fn cylinder10(placement: Rigid2) -> Laid {
        Laid {
            surface: Surface::Cylinder {
                frame: Frame {
                    origin: [0.0, 0.0, 0.0],
                    x_axis: [1.0, 0.0, 0.0],
                    y_axis: [0.0, 1.0, 0.0],
                },
                radius: 10.0,
            },
            depth: 0.0,
            placement,
            mirrored: false,
        }
    }

    /// A line given far end first lays the same tangent plane.
    #[test]
    fn a_reversed_line_lays_the_same_plane() {
        let c = cylinder10(Rigid2::turn(-2.1).then(&Rigid2::shifted(Vec2::new(-4.0, 9.0))));
        let a = c.placement.point(Vec2::new(0.0, 5.0)).to_array();
        let b = c.placement.point(Vec2::new(0.0, 0.0)).to_array();
        let t = next_plane(&c, [a, b]);
        let q = c.placement.point(Vec2::new(-6.0, 2.0)).to_array();
        near(fold(&t, q), [10.0, -6.0, 2.0]);
    }

    fn cone() -> Laid {
        Laid {
            surface: Surface::Cone {
                frame: Frame {
                    origin: [0.0, 0.0, 0.0],
                    x_axis: [1.0, 0.0, 0.0],
                    y_axis: [0.0, 1.0, 0.0],
                },
                radius_at_origin: 5.0,
                half_angle: 0.3,
            },
            depth: 0.0,
            placement: Rigid2::IDENTITY,
            mirrored: false,
        }
    }

    /// The cone's ruling at u, its natural normal there, and the flat's unit way across the ruling
    /// (a quarter turn on from its way out from the apex).
    fn cone_ruling(u: f64) -> (Vec3, Vec3, Vec2) {
        let (s, c) = det::sin_cos(u);
        let (sa, ca) = det::sin_cos(0.3);
        let radial = Vec3::new(c, s, 0.0);
        let along = (Vec3::new(0.0, 0.0, 1.0) + radial * det::tan(0.3))
            .length_and_unit()
            .unwrap()
            .1;
        let normal = radial * ca - Vec3::new(0.0, 0.0, 1.0) * sa;
        let (fs, fc) = det::sin_cos(-u * sa);
        (along, normal, Vec2::new(-fs, fc))
    }

    /// A cone's tangent plane along the ruling at u = 0.4 holds the ruling, and a flat point 2 across
    /// it folds 2 along `normal × along` from the ruling's point.
    #[test]
    fn a_cone_tangent_plane_is_the_plane_of_its_ruling_and_normal() {
        let k = cone();
        let chart = Chart::of(&k.surface, 0.0).unwrap();
        let a = chart.point([0.4, 0.0]).unwrap().to_array();
        let b = chart.point([0.4, 3.0]).unwrap().to_array();
        let t = next_plane(&k, [a, b]);
        let m = chart.point([0.4, 1.5]).unwrap();
        let on = chart.lift([0.4, 1.5], 0.0).unwrap();
        near(fold(&t, m.to_array()), on.to_array());
        let (along, normal, across) = cone_ruling(0.4);
        let q = m + across * 2.0;
        near(
            fold(&t, q.to_array()),
            (on + normal.cross(along) * 2.0).to_array(),
        );
    }

    /// The cylinder of radius 3 under a cone's ruling at u = 0.4 (depth 0): a flat point at arc 1
    /// across folds `3 sin(1/3)` across and `3 (1 - cos(1/3))` down the normal from the ruling.
    #[test]
    fn a_cylinder_under_a_cone_ruling_rolls_away_from_it() {
        let k = cone();
        let chart = Chart::of(&k.surface, 0.0).unwrap();
        let a = chart.point([0.4, 0.0]).unwrap().to_array();
        let b = chart.point([0.4, 3.0]).unwrap().to_array();
        let cyl = next_cylinder(&k, [a, b], 3.0, AxisSide::Minus);
        assert!(!cyl.mirrored);
        let m = chart.point([0.4, 1.5]).unwrap();
        let on = chart.lift([0.4, 1.5], 0.0).unwrap();
        near(fold(&cyl, m.to_array()), on.to_array());
        let (along, normal, across) = cone_ruling(0.4);
        let (s, c) = det::sin_cos(1.0 / 3.0);
        let want = on + normal.cross(along) * (3.0 * s) - normal * (3.0 * (1.0 - c));
        near(fold(&cyl, (m + across).to_array()), want.to_array());
    }

    /// A cone line through the apex is no ruling: its ends lie on opposite rays.
    #[test]
    fn a_cone_line_through_the_apex_is_refused() {
        let chart = Chart::of(&cone().surface, 0.0).unwrap();
        let a = chart.point([0.4, 0.0]).unwrap();
        let line = [a, a * -2.0];
        let e = tangent_plane(&chart, &Rigid2::IDENTITY, false, line, 0.0).unwrap_err();
        assert_eq!(e.develop_failure(), Some(&DevelopFailure::AtApex));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
