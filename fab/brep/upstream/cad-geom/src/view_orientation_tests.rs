
    use cad_values::{Vec2, Vec3};

    use super::{
        aligned_rotation, in_plane_degrees, longest_straight, paper_sight, same_sight,
        turned_looking,
    };

    #[test]
    fn a_quarter_turn_of_the_front_basis_looks_along_y_with_x_up() {
        let (direction, up) = turned_looking(Vec3::X, Vec3::Z, 1.0, 0.0);
        assert_eq!(direction, Vec3::Y);
        assert_eq!(up, Vec3::X);
        assert!(same_sight(paper_sight(Vec3::X, Vec3::Z), direction));
        assert!(!same_sight(direction, Vec3::Z));
        assert_eq!(in_plane_degrees(up, Vec3::X, Vec3::Z), 90.0);

        let (direction, up) = turned_looking(Vec3::X, Vec3::Z, 0.0, 1.0);
        assert_eq!(direction, Vec3::Y);
        assert_eq!(up, Vec3::Z);
        assert_eq!(in_plane_degrees(up, Vec3::X, Vec3::Z), 0.0);
    }

    #[test]
    fn an_eye_gives_the_orbit_angles_of_its_view() {
        use super::{EyeRefusal, eye_angles};
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};
        let near = |a: f64, b: f64| (a - b).abs() < 1e-12;
        // From the front (-Y) looking along +Y: heading 0, level.
        let a = eye_angles(Vec3::new(0.0, -10.0, 0.0), Vec3::ZERO, None).unwrap();
        assert!(near(a.yaw, 0.0) && near(a.pitch, 0.0) && near(a.distance, 10.0) && a.roll == 0.0);
        // From +X looking along -X: a quarter turn clockwise seen from above is -π/2.
        let a = eye_angles(Vec3::new(5.0, 0.0, 0.0), Vec3::ZERO, None).unwrap();
        assert!(near(a.yaw, -FRAC_PI_2) && near(a.pitch, 0.0));
        // Up and to the front: pitch 45°, distance along the diagonal.
        let a = eye_angles(Vec3::new(0.0, -3.0, 3.0), Vec3::ZERO, None).unwrap();
        assert!(near(a.pitch, FRAC_PI_4) && near(a.distance, 18f64.sqrt()));
        // Straight down: heading 0, pitch π/2; +Y up on screen is no turn, +X up is a quarter turn.
        let top = Vec3::new(0.0, 0.0, 7.0);
        let a = eye_angles(top, Vec3::ZERO, Some(Vec3::Y)).unwrap();
        assert!(near(a.yaw, 0.0) && near(a.pitch, FRAC_PI_2) && near(a.roll, 0.0));
        let a = eye_angles(top, Vec3::ZERO, Some(Vec3::X)).unwrap();
        assert!(near(a.roll.abs(), FRAC_PI_2));
        // World +Z up on a level view is roll 0; leaning it toward the screen's right turns it.
        let a = eye_angles(Vec3::new(0.0, -10.0, 0.0), Vec3::ZERO, Some(Vec3::Z)).unwrap();
        assert!(near(a.roll, 0.0));
        let a = eye_angles(
            Vec3::new(0.0, -10.0, 0.0),
            Vec3::ZERO,
            Some(Vec3::new(1.0, 0.0, 1.0)),
        )
        .unwrap();
        assert!(near(a.roll, -FRAC_PI_4));
        assert_eq!(
            eye_angles(Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 2.0, 3.0), None),
            Err(EyeRefusal::EyeOnTarget)
        );
        assert_eq!(
            eye_angles(Vec3::new(f64::INFINITY, 0.0, 0.0), Vec3::ZERO, None),
            Err(EyeRefusal::EyeOnTarget)
        );
        assert_eq!(
            eye_angles(top, Vec3::ZERO, Some(Vec3::Z)),
            Err(EyeRefusal::UpAlongSight)
        );
        assert_eq!(
            eye_angles(top, Vec3::ZERO, Some(Vec3::ZERO)),
            Err(EyeRefusal::UpAlongSight)
        );
    }

    #[test]
    fn line_alignment_keeps_the_nearest_half_turn_and_existing_quarter_turn() {
        let edge = [Vec2::ZERO, Vec2::new(1.0, 1.0)];
        for (vertical, quarter, current, expected) in [
            (false, 0.0, 0.0, 315.0),
            (true, 0.0, 0.0, 45.0),
            (false, 90.0, 0.0, 45.0),
            (false, 0.0, 200.0, 135.0),
            (false, 0.0, 720.0, 315.0),
        ] {
            for selected in [edge, [edge[1], edge[0]]] {
                assert_eq!(
                    aligned_rotation(selected, vertical, quarter, current).unwrap(),
                    expected
                );
            }
        }
        assert_eq!(
            aligned_rotation([Vec2::ZERO, Vec2::Y], false, 0.0, 0.0).unwrap(),
            270.0,
            "clockwise at a tie"
        );
    }

    #[test]
    fn longest_straight_keeps_source_order_at_equal_lengths_and_rejects_bad_lines() {
        let first = [Vec2::ZERO, Vec2::new(3.0, 4.0)];
        let same = [Vec2::ZERO, Vec2::new(0.0, 5.0)];
        assert_eq!(
            longest_straight([[Vec2::ZERO; 2], first, same]).unwrap(),
            first
        );
        assert!(longest_straight([]).is_err());
        assert!(longest_straight([[Vec2::ZERO; 2]]).is_err());
        assert!(longest_straight([first, [Vec2::ZERO, Vec2::new(f64::INFINITY, 0.0)]]).is_err());
        assert!(aligned_rotation([Vec2::ZERO; 2], false, 0.0, 0.0).is_err());
        assert!(aligned_rotation(first, false, f64::NAN, 0.0).is_err());
        assert!(aligned_rotation(first, false, 0.0, f64::INFINITY).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
