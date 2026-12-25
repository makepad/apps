
    use super::*;

    /// A point's distance from a box: 0 inside and on the sides, straight across beside a side,
    /// to the corner off a corner; +∞ from an empty box or for a point that is not finite.
    #[test]
    fn a_points_distance_from_a_box_is_to_its_nearest_point() {
        let b = Aabb2 {
            min: Vec2::new(0.0, 0.0),
            max: Vec2::new(4.0, 2.0),
        };
        assert_eq!(b.distance_to(Vec2::new(1.0, 1.0)), 0.0, "inside");
        assert_eq!(b.distance_to(Vec2::new(4.0, 2.0)), 0.0, "on a corner");
        assert_eq!(b.distance_to(Vec2::new(6.0, 1.0)), 2.0, "beside a side");
        assert_eq!(
            b.distance_to(Vec2::new(-1.0, 1.0)),
            1.0,
            "beside the other side"
        );
        assert_eq!(b.distance_to(Vec2::new(7.0, 6.0)), 5.0, "off a corner");
        assert_eq!(Aabb2::EMPTY.distance_to(Vec2::ZERO), f64::INFINITY);
        let inverted = Aabb2 {
            min: Vec2::new(1.0, 0.0),
            max: Vec2::new(0.0, 1.0),
        };
        assert_eq!(
            inverted.distance_to(Vec2::new(0.5, 0.5)),
            f64::INFINITY,
            "a box with its corners crossed holds nothing"
        );
        assert_eq!(b.distance_to(Vec2::new(f64::NAN, 0.0)), f64::INFINITY);
        assert_eq!(b.distance_to(Vec2::new(f64::INFINITY, 0.0)), f64::INFINITY);
    }

    #[test]
    fn a_box_from_points_holds_them_and_grows() {
        let b: Aabb2 = [
            Vec2::new(1.0, 2.0),
            Vec2::new(-1.0, 0.0),
            Vec2::new(f64::INFINITY, 0.0),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            (b.min, b.max),
            (Vec2::new(-1.0, 0.0), Vec2::new(1.0, 2.0)),
            "the infinite point is skipped"
        );
        assert!(
            b.contains(Vec2::new(0.0, 1.0))
                && !b.contains(Vec2::new(0.0, 3.0))
                && !b.contains(Vec2::new(f64::NAN, 1.0))
        );
        assert!(b.inflated(1.0).contains(Vec2::new(0.0, 3.0)));
        assert!(Aabb2::EMPTY.inflated(1e9).is_empty() && !Aabb2::EMPTY.contains(Vec2::ZERO));
        let far = Aabb2 {
            min: Vec2::new(2.0, 0.0),
            max: Vec2::new(3.0, 1.0),
        };
        assert!(!b.meets(&far) && b.inflated(1.0).meets(&far) && !b.meets(&Aabb2::EMPTY));
        let beside = Aabb2 {
            min: Vec2::new(1.0, 0.0),
            max: Vec2::new(2.0, 2.0),
        };
        assert!(
            b.meets(&beside) && !b.overlaps(&beside),
            "an edge shared is no overlap"
        );
        assert!(
            b.inflated(0.5).overlaps(&beside)
                && !b.overlaps(&Aabb2::EMPTY)
                && !Aabb2::EMPTY.overlaps(&b)
        );
        assert_eq!(b.union(&far).max, Vec2::new(3.0, 2.0));
        assert_eq!(b.relative(Vec2::new(0.0, 1.0)), Vec2::new(0.5, 0.5));
    }

    #[test]
    fn a_centred_box_shrinks_evenly_to_fit_and_never_grows() {
        let at = Vec2::new(10.0, 20.0);
        let small = Aabb2::centred_within(at, Vec2::new(4.0, 2.0), Vec2::new(100.0, 100.0));
        assert_eq!(
            small.map(|b| (b.min, b.max)),
            Some((Vec2::new(8.0, 19.0), Vec2::new(12.0, 21.0))),
            "a box that fits keeps its size"
        );
        let wide = Aabb2::centred_within(at, Vec2::new(400.0, 100.0), Vec2::new(200.0, 200.0));
        assert_eq!(
            wide.map(|b| (b.min, b.max)),
            Some((Vec2::new(-90.0, -5.0), Vec2::new(110.0, 45.0))),
            "the tighter side sets one scale for both"
        );
        for (size, limit) in [
            (Vec2::ZERO, Vec2::new(1.0, 1.0)),
            (Vec2::new(-1.0, 1.0), Vec2::new(1.0, 1.0)),
            (Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)),
            (Vec2::new(f64::NAN, 1.0), Vec2::new(1.0, 1.0)),
            (Vec2::new(1.0, 1.0), Vec2::new(f64::INFINITY, 1.0)),
            (Vec2::new(f64::MAX, 1.0), Vec2::new(f64::MIN_POSITIVE, 1.0)),
        ] {
            assert_eq!(
                Aabb2::centred_within(at, size, limit),
                None,
                "{size:?} in {limit:?}"
            );
        }
        assert_eq!(
            Aabb2::centred_within(
                Vec2::new(f64::NAN, 0.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(1.0, 1.0)
            ),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
