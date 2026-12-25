
    use super::*;

    #[test]
    fn only_a_complete_revolution_can_be_recharted_in_either_uv_order() {
        use crate::geom::extent2d::Extent2d;
        use crate::surface::torus::{Torus, TorusOptions};

        let k = Kernel::default();
        for (arc, full) in [
            (180.0, false),
            (crate::geom::certified::next_down(360.0), false),
            (360.0, true),
        ] {
            let angles = Extent2d::from_bounds(0.0, 0.0, arc, 90.0);
            let mut s = Surface::from(
                Torus::create_canonical(
                    &k,
                    &Axis2Placement::IDENTITY,
                    5.0,
                    2.0,
                    TorusOptions::default(),
                    Some(&angles),
                )
                .unwrap(),
            );
            assert_eq!(full_revolution(&s), full);
            s.swap_uv(&k).unwrap();
            assert_eq!(full_revolution(&s), full);
        }
    }

    #[test]
    fn the_seam_turn_preserves_an_oblique_screw_axis() {
        let origin = Vec3::new(1.0, -4.0, 7.0);
        let direction = Vec3::new(2.0, 3.0, -1.0).unitize().unwrap();
        let frame = seam_frame(origin, direction).unwrap();
        assert_eq!(frame.origin(), origin);
        assert!(frame.x_axis().dot(direction).abs() <= 4.0 * f64::EPSILON);
        assert!(frame.y_axis().dot(direction).abs() <= 4.0 * f64::EPSILON);
        assert!((frame.z_axis() - direction).length() <= 4.0 * f64::EPSILON);
    }

    #[test]
    fn moving_to_or_across_a_seam_is_symmetric_and_requires_a_resolved_source_side() {
        let t = 1e-5;
        let err = Ivl::from(t / 4.0);
        for sign in [-1.0, 1.0] {
            let from = Ivl::from(sign * 0.1);
            assert!(reaches_meridian(from, Ivl::from(-sign * 0.02), err, t));
            assert!(reaches_meridian(from, Ivl::from(0.0), err, t));
            assert!(!reaches_meridian(from, Ivl::from(sign * 0.02), err, t));
            assert!(!reaches_meridian(from, Ivl::from(sign * t), err, t));
            assert!(!reaches_meridian(
                Ivl::from(sign * t),
                Ivl::from(0.0),
                err,
                t
            ));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
