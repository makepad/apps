
    use super::*;

    /// A rectangle's centre is its middle, a disc's its centre, a ring's (two circles) its centre,
    /// whatever point of the outline the plane goes through.
    #[test]
    fn an_outlines_centre_is_the_middle_of_what_it_covers() {
        let rect = FlatOutline {
            normal: Vec3::Z,
            points: vec![
                Vec3::new(2.0, 1.0, 5.0),
                Vec3::new(12.0, 1.0, 5.0),
                Vec3::new(12.0, 7.0, 5.0),
                Vec3::new(2.0, 7.0, 5.0),
            ],
            circles: Vec::new(),
        };
        assert_eq!(rect.centre(), Some(Vec3::new(7.0, 4.0, 5.0)));
        let ring = FlatOutline {
            normal: Vec3::new(0.0, 0.0, -1.0),
            points: Vec::new(),
            circles: vec![
                (Vec3::new(3.0, 4.0, 2.0), Vec3::new(3.0, 1.0, 2.0)),
                (Vec3::new(3.0, 4.0, 2.0), Vec3::new(8.0, 4.0, 2.0)),
            ],
        };
        assert_eq!(ring.centre(), Some(Vec3::new(3.0, 4.0, 2.0)));
        let shadow = ring.shadow(&ring.plane().expect("plane"));
        assert_eq!(
            shadow.size(),
            Vec2::new(10.0, 10.0),
            "the outer circle's reach"
        );
        assert_eq!(FlatOutline::default().centre(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
