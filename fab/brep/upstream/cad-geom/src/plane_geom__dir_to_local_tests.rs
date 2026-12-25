
    use super::*;

    #[test]
    fn edge_run_probes_follow_the_plane_axes_and_origin() {
        let plane = Plane {
            origin: Vec3::new(10.0, 20.0, 30.0),
            ..Plane::YZ
        };
        let p = EdgeRunProbes::new(&plane, Vec2::ZERO, Vec2::X, Vec2::Y, 2.0, 0.25);
        assert_eq!(p.tip, plane.origin);
        assert_eq!(p.inset, Vec3::new(10.0, 21.0, 30.0));
        assert_eq!(p.tip_end, Vec3::new(10.0, 20.0, 32.0));
        assert_eq!(p.inset_end, Vec3::new(10.0, 21.0, 32.0));
        assert_eq!(p.first_step, Vec3::new(10.0, 20.0, 30.25));
    }

    /// A direction's sketch parts don't depend on where the plane is: on a level plane far from the
    /// origin they are its x and y; on a tilted plane they undo `dir_to_world`, match the
    /// difference of two points' `to_local`, and drop the part along the normal.
    #[test]
    fn a_directions_sketch_parts_are_its_parts_along_the_axes() {
        let level = Plane::from_normal(Vec3::new(5.0, 6.0, 7.0), Vec3::Z).expect("plane");
        assert_eq!(
            level.dir_to_local(Vec3::new(3.0, 4.0, 9.0)),
            Vec2::new(3.0, 4.0)
        );
        let tilted = Plane::new(Vec3::new(-2.0, 1.0, 4.0), Vec3::X, Vec3::new(0.0, 1.0, 1.0))
            .expect("plane");
        let near = |a: Vec2, b: Vec2| (a.x - b.x).abs() <= 1e-12 && (a.y - b.y).abs() <= 1e-12;
        let v = Vec2::new(7.5, -3.25);
        assert!(near(tilted.dir_to_local(tilted.dir_to_world(v)), v));
        let (a, b) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(-4.0, 8.0, 0.5));
        assert!(near(
            tilted.dir_to_local(b - a),
            tilted.to_local(b) - tilted.to_local(a)
        ));
        assert!(near(
            tilted.dir_to_local(tilted.normal() * 9.0),
            Vec2::new(0.0, 0.0)
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
