
    use super::{Aabb3, Vec3};

    #[test]
    fn fractions_of_a_box_whose_span_overflows_stay_finite() {
        let b = Aabb3 {
            min: Vec3::new(-1e308, -6.0, 4.0),
            max: Vec3::new(1e308, -2.0, 12.0),
        };
        assert_eq!(
            b.point_at_fractions(Vec3::new(0.5, 0.25, 0.75)),
            Vec3::new(0.0, -5.0, 10.0)
        );
        // The small y and z terms cannot change the rounded length of either scaled corner.
        assert_eq!(
            b.scaled_corner_lengths(64. * f64::EPSILON),
            128. * f64::EPSILON * 1e308
        );
    }

    #[test]
    fn half_space_clearance_preserves_contact_and_requires_every_margin() {
        // A 3 by 4 box has diagonal 5, so the size margin is 6e-9.
        let b = Aabb3 {
            min: Vec3::ZERO,
            max: Vec3::new(3.0, 4.0, 0.0),
        };
        let small = Some([1e-10, 1e-10]);
        assert_eq!(b.half_space_side([-3.0, 0.0], None), Some(false));
        assert_eq!(b.half_space_side([0.0, 3.0], None), Some(true));
        assert_eq!(b.half_space_side([-1.0, 1.0], None), None);
        assert_eq!(b.half_space_side([-3.0, 0.0], small), None);
        assert_eq!(b.half_space_side([-3.0, -5e-9], small), None);
        assert_eq!(b.half_space_side([-3.0, -7e-9], small), Some(false));
        assert_eq!(b.half_space_side([7e-9, 3.0], small), Some(true));
        for margins in [[0.1, 0.2], [0.2, 0.1]] {
            assert_eq!(b.half_space_side([-3.0, -0.2], Some(margins)), None);
            assert_eq!(b.half_space_side([-3.0, -0.3], Some(margins)), Some(false));
        }
        for bad in [0.0, -1.0, f64::INFINITY, f64::NAN] {
            assert_eq!(b.half_space_side([-3.0, -1.0], Some([bad, 0.1])), None);
            assert_eq!(b.half_space_side([-3.0, -1.0], Some([0.1, bad])), None);
        }
        assert_eq!(b.half_space_side([-1.0, -3.0], small), None);
        assert_eq!(b.half_space_side([f64::NAN, -1.0], small), None);
        assert_eq!(Aabb3::EMPTY.half_space_side([-3.0, -1.0], small), None);
    }

    /// A unit box turned a quarter turn about z and moved by (10, 0, 0): its image's box is
    /// [9, 10] x [0, 1] x [0, 1], from the corners alone. An empty box stays empty.
    #[test]
    fn the_image_of_a_box_is_the_box_of_its_corners_images() {
        let mut b = Aabb3::EMPTY;
        b.add(Vec3::new(0.0, 0.0, 0.0));
        b.add(Vec3::new(1.0, 1.0, 1.0));
        let turned = b.image_bounds(|p| Vec3::new(10.0 - p.y, p.x, p.z));
        assert_eq!(turned.min, Vec3::new(9.0, 0.0, 0.0));
        assert_eq!(turned.max, Vec3::new(10.0, 1.0, 1.0));
        assert!(Aabb3::EMPTY.image_bounds(|p| p).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
