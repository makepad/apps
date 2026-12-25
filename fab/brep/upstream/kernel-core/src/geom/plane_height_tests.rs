
    use super::*;

    #[test]
    fn a_line_meets_the_planes_it_crosses_and_not_one_it_runs_along() {
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        // The line along x through (0, 1, 2): it crosses x = 5 at distance 5, runs along
        // y = 1 and z = 0.
        let met = line_planes_meet(
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(1.0, 1.0, 2.0),
            &[(x, 5.0), (y, 1.0), (z, 0.0)],
            1e-9,
        );
        assert_eq!(met, vec![(5.0, Vec3::new(5.0, 1.0, 2.0))]);
        // A segment of no length meets nothing.
        assert!(line_planes_meet(
            Vec3::new(0.0, 1.0, 2.0),
            Vec3::new(0.0, 1.0, 2.0),
            &[(x, 5.0)],
            1e-9
        )
        .is_empty());
    }

    #[test]
    fn three_planes_meet_at_a_box_corner_and_not_along_a_ridge() {
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        assert_eq!(
            three_planes_meet([(x, 2.0), (y, 3.0), (z, 4.0)]),
            Some(Vec3::new(2.0, 3.0, 4.0))
        );
        // Three planes through the z axis share it: no corner.
        let s = 0.5_f64.sqrt();
        assert_eq!(
            three_planes_meet([(x, 0.0), (y, 0.0), (Vec3::new(s, s, 0.0), 0.0)]),
            None
        );
    }

    #[test]
    fn a_section_faces_back_when_its_normal_and_the_one_before_part_along_the_step() {
        let (x, y, z) = (
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        let o = Vec3::new(0.0, 0.0, 0.0);
        // Parallel planes: the normals decide, whichever way the step runs.
        assert!(!faces_back(z, o, z, Vec3::new(3.0, 0.0, 10.0)));
        assert!(faces_back(z, o, -z, Vec3::new(3.0, 0.0, 10.0)));
        assert!(!faces_back(z, o, z, Vec3::new(3.0, 0.0, -10.0)));
        // A quarter turn about z (#17580): a section on y = 0 facing +y, then one on x = 20
        // beyond it, its middle ahead along both: facing +x it faces along, facing -x back.
        let (m0, m1) = (Vec3::new(-15.0, 0.0, 5.0), Vec3::new(0.0, 15.0, 5.0));
        assert!(faces_back(y, m0, -x, m1), "facing -x, against the step");
        assert!(!faces_back(y, m0, x, m1), "facing +x, along the step");
        // A normal square to the step faces neither way.
        assert!(!faces_back(z, o, -z, Vec3::new(5.0, 0.0, 0.0)));
        assert!(!faces_back(z, o, -z, Vec3::new(0.0, 0.0, f64::NAN)));
    }

    #[test]
    fn a_polyline_leaves_a_plane_where_it_crosses_it_or_a_run_along_it_ends() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let o = Vec3::new(0.0, 0.0, 0.0);
        let p = |x: f64, zz: f64| Vec3::new(x, 0.0, zz);
        // Down through the plane, along it, up off it, back down onto it.
        let line = [
            p(0.0, 2.0),
            p(1.0, -2.0),
            p(2.0, 0.0),
            p(3.0, 0.0),
            p(4.0, 1.0),
            p(5.0, 0.0),
        ];
        let left = plane_departures(&line, o, z, 1.0e-9);
        assert_eq!(left.len(), 2, "{left:?}");
        assert_eq!(left[0].0, 0);
        assert!((left[0].1 - p(0.5, 0.0)).length() < 1.0e-12, "{left:?}");
        assert_eq!(left[1].0, 3);
        assert!(
            (left[1].1 - p(3.0, 0.0)).length() < 1.0e-12,
            "the run along the plane leaves at its end"
        );
        assert!(plane_departures(&line[..1], o, z, 1.0e-9).is_empty());
    }

    #[test]
    fn a_plane_square_to_the_direction_at_its_height_is_found() {
        let (o, n) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.0, 1.0));
        let at = |z: f64, face_n: Vec3| {
            is_square_plane_at(Vec3::new(9.0, -4.0, 3.0 + z), face_n, o, n, 5.0, 1.0e-6)
        };
        assert!(at(5.0, n));
        assert!(
            at(5.0, -n),
            "a plane facing the other way is the same plane"
        );
        assert!(at(5.0 + 0.5e-6, n));
        assert!(!at(5.0 + 2.0e-6, n), "past the tolerance");
        assert!(!at(0.0, n), "at another height");
        assert!(
            !at(5.0, Vec3::new(1.0, 0.0, 0.0)),
            "not square to the direction"
        );
        assert!(!at(5.0, Vec3::new(1.0e-8, 0.0, 1.0)), "tilted past 1e-9");
    }

    #[test]
    fn a_value_that_is_not_finite_is_no_such_plane() {
        let (o, n) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        assert!(!is_square_plane_at(
            Vec3::new(0.0, 0.0, f64::NAN),
            n,
            o,
            n,
            0.0,
            1.0
        ));
        assert!(!is_square_plane_at(
            Vec3::new(0.0, 0.0, 0.0),
            n,
            o,
            n,
            f64::NAN,
            1.0
        ));
    }

    #[test]
    fn a_face_is_on_the_plane_only_when_every_corner_is() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let flat = [
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(1000.0, 0.0, 10.0),
            Vec3::new(1000.0, 1000.0, 10.0),
            Vec3::new(0.0, 1000.0, 10.0),
        ];
        assert!(is_face_on_plane_at(z, &flat, z, 10.0, 1.0e-3));
        assert!(
            !is_face_on_plane_at(-z, &flat, z, 10.0, 1.0e-3),
            "facing the other way"
        );
        assert!(!is_face_on_plane_at(z, &[], z, 10.0, 1.0e-3), "no corners");
        assert!(is_point_at(
            Vec3::new(5.0, 5.0, 10.0 + 5.0e-4),
            z,
            10.0,
            1.0e-3
        ));
        // Tilted 4e-5 rad about x through (0, 0, 10) (sin, 1 - cos and tan to 1e-14): the
        // normals pass a 1e-9 dot test and the planes agree at (0, 0, 10), but the far side
        // of the 1000 face is 0.04 off.
        let (sin, cos, tan) = (4.0e-5, 1.0 - 8.0e-10, 4.0e-5);
        let tilted_n = Vec3::new(0.0, -sin, cos);
        assert!(z.dot(tilted_n) > 1.0 - SAME_WAY);
        let tilted: Vec<Vec3> = flat
            .iter()
            .map(|p| Vec3::new(p.x, p.y, 10.0 + p.y * tan))
            .collect();
        assert!(is_point_at(
            Vec3::new(0.0, 0.0, 10.0),
            tilted_n,
            10.0 * cos,
            1.0e-9
        ));
        assert!(!is_face_on_plane_at(tilted_n, &tilted, z, 10.0, 1.0e-3));
        assert!(!is_point_at(tilted[2], z, 10.0, 1.0e-3));
        assert!(!is_point_at(Vec3::new(0.0, 0.0, f64::NAN), z, 10.0, 1.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
