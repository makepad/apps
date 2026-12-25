
    use super::*;
    use crate::profile::Seg2Geom;

    #[test]
    fn the_two_skin_limits_reverse_with_the_plane() {
        let frame = Rigid3 {
            shift: Vec3::new(25.0, 0.0, 0.0),
            ..Rigid3::IDENTITY
        };
        // A 100 by 40 rectangle centred on the slab origin.
        let extent = |u: Vec2| {
            let reach = 50.0 * u.x.abs() + 20.0 * u.y.abs();
            Some((-reach, reach))
        };
        let bounds = |mask: &Region2| {
            let mut b = Aabb2::EMPTY;
            for s in &mask.outer.segs {
                b.add(s.start());
            }
            assert!(b.min.y < -20.0 && b.max.y > 20.0);
            b
        };
        // x + z = 40 crosses the skins at local x = 15 and x = 12.5.
        let through = Vec3::new(40.0, 0.0, 0.0);
        let tool = Plane::from_normal(through, Vec3::X + Vec3::Z).expect("plane");
        let ([right, left], gap) = slab_clip_masks(&frame, 2.5, &tool, extent).expect("cut");
        assert!((bounds(&right).min.x - 15.0).abs() < 1e-12);
        assert!((bounds(&left).max.x - 12.5).abs() < 1e-12);
        assert!((gap - 2.5).abs() < 1e-12);
        let (reversed, width) =
            slab_clip_masks(&frame, 2.5, &tool.flipped(false), extent).expect("cut");
        let [first, second] = reversed;
        assert_eq!(bounds(&first), bounds(&left));
        assert_eq!(bounds(&second), bounds(&right));
        assert_eq!(width, gap);
    }

    #[test]
    fn a_square_cut_loses_no_width_and_both_sides_need_full_depth() {
        let frame = Rigid3::IDENTITY;
        let extent = |_| Some((0.0, 100.0));
        let at = Vec3::new(5.0, 0.0, 0.0);
        let tool = Plane::from_normal(at, Vec3::X).expect("plane");
        let (_, gap) = slab_clip_masks(&frame, 5.0, &tool, extent).expect("cut");
        assert_eq!(gap, 0.0);
        assert!(slab_clip_masks(&frame, 5.0, &Plane::XY, extent).is_none());
        let slanted = Plane::from_normal(at, Vec3::X + Vec3::Z).expect("plane");
        assert!(slab_clip_masks(&frame, 6.0, &slanted, extent).is_none());
    }

    #[test]
    fn a_transverse_cut_rebases_both_charts_and_trimmed_spans() {
        let frame = Rigid3::frame(Vec3::ZERO, Vec3::Y, -Vec3::X).expect("frame");
        let tool = Plane::from_normal(Vec3::new(0.0, 17.0, 0.0), -Vec3::Y).expect("plane");
        let origin = Vec2::new(5.0, 4.0);
        let cut = transverse_cut(&frame, origin, Vec2::X, 30.0, &tool).expect("cut");
        assert!(cut.start_positive);
        assert_eq!((cut.before, cut.after), (12.0, 18.0));
        assert_eq!(cut.point_on(origin, Vec2::X), Vec2::new(17.0, 4.0));
        assert_eq!(cut.point_on(Vec2::Y, -Vec2::Y), Vec2::new(0.0, -11.0));
        assert_eq!(
            cut.split_span((1.0, 28.0)),
            Some([(1.0, 12.0), (0.0, 16.0)])
        );
        assert!(cut.split_span((12.0, 29.0)).is_none());
        assert!(transverse_cut(&frame, origin, Vec2::X, 12.0, &tool).is_none());
        assert!(transverse_cut(&frame, origin, Vec2::Y, 30.0, &tool).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
