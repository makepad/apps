
    use super::*;

    #[test]
    fn the_walls_direction_is_their_common_line() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let o = Vec3::new(0.0, 0.0, 0.0);
        let flat = |normal| Ruling::Plane { normal, origin: o };
        let about = |axis| Ruling::Axis {
            origin: o,
            axis,
            radius: 1.0,
        };
        // two planar walls, normals x and y: the walls hold z
        let d = walls_direction(&[flat(x), flat(y)], z).unwrap();
        assert!(d.cross(z).length() < 1e-15);
        // a cylinder about z and a plane of normal x
        let d = walls_direction(&[about(z), flat(x)], z).unwrap();
        assert!(d.cross(z).length() < 1e-15);
        // parallel planes: up the wall
        let d = walls_direction(&[flat(y), flat(y * -1.0)], z).unwrap();
        assert!(d.cross(z).length() < 1e-15);
        // a cylinder about z and a plane of normal z: no common line
        assert!(walls_direction(&[about(z), flat(z)], x).is_none());
        // cylinders about x and about z
        assert!(walls_direction(&[about(x), about(z)], x).is_none());
    }

    #[test]
    fn a_cylinder_outside_surface_holds_the_material_inside() {
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let axis = Vec3::new(0.0, 0.0, 1.0);
        let cyl = Implicit::Cone {
            origin,
            axis,
            radius: 10.0,
            tan_angle: 0.0,
        };
        let p = Vec3::new(10.0, 0.0, 3.0);
        let out = Outside::of(cyl, p, Vec3::new(1.0, 0.0, 0.0)).unwrap();
        assert!((out.depth(Vec3::new(9.5, 0.0, 0.0)) - 0.5).abs() < 1e-15);
        assert!((out.depth(Vec3::new(0.0, 10.25, 7.0)) + 0.25).abs() < 1e-15);
        // a bore: the material outside the cylinder
        assert!(Outside::of(cyl, p, Vec3::new(-1.0, 0.0, 0.0)).is_none());
        // a plane's outward normal is the face's
        let plane = Implicit::Plane {
            origin,
            normal: axis,
        };
        let down = Outside::of(plane, origin, axis * -1.0).unwrap();
        assert!((down.depth(Vec3::new(0.0, 0.0, 2.0)) - 2.0).abs() < 1e-15);
    }

    /// A stadium (two lines 20 long, two half circles r 6), its pieces' signed areas summing to
    /// 20 · 12 + 36 pi counter-clockwise, and the negative of that turned round.
    #[test]
    fn a_loop_s_area_is_the_sum_of_its_pieces() {
        use crate::math::PI;
        let pieces = [
            Piece::Line {
                a: [20.0, 9.0],
                b: [40.0, 9.0],
            },
            Piece::Arc {
                center: [40.0, 15.0],
                radius: 6.0,
                start: -PI / 2.0,
                sweep: PI,
            },
            Piece::Line {
                a: [40.0, 21.0],
                b: [20.0, 21.0],
            },
            Piece::Arc {
                center: [20.0, 15.0],
                radius: 6.0,
                start: PI / 2.0,
                sweep: PI,
            },
        ];
        let area: f64 = 0.5 * pieces.iter().map(Piece::twice_area).sum::<f64>();
        let want = 240.0 + 36.0 * PI;
        assert!((area - want).abs() < 1e-11, "{area} vs {want}");
        let back: f64 = 0.5
            * pieces
                .iter()
                .map(|p| p.reversed().twice_area())
                .sum::<f64>();
        assert!((back + want).abs() < 1e-11);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
