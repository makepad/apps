
    use super::*;

    /// `may_move` over a box is false only when it is false at every point of the box, and at
    /// one point it is the domain test `classify_param_on_faces` answers "stays" by.
    #[test]
    fn a_box_is_left_out_only_when_each_of_its_points_stays() {
        let domain = |a: [f64; 2], b: [f64; 2]| {
            let mut d = Extent2d::from_point(Point2::new(a[0], a[1]));
            d = d.union(&Extent2d::from_point(Point2::new(b[0], b[1])));
            d
        };
        let old = domain([0.0, 0.0], [10.0, 10.0]);
        let new = domain([4.0, 4.0], [5.0, 5.0]);
        let at = [
            -1.0,
            -EFF_ZERO,
            0.0,
            3.0,
            4.0 - 2.0 * EFF_ZERO,
            4.0,
            4.5,
            5.0,
            5.0 + 2.0 * EFF_ZERO,
            7.0,
            10.0,
            11.0,
        ];
        let point = |x: f64, y: f64| Extent3d::from_point(Point3::new(x, y, x));
        let stays = |x: f64, y: f64| {
            let p = Point2::new(x, y);
            old.contains_point(p, EFF_ZERO) && !new.contains_point(p, EFF_ZERO)
        };
        let mut left_out = 0;
        for &x in &at {
            for &y in &at {
                assert_eq!(!may_move(&point(x, y), &old, &new), stays(x, y), "{x} {y}");
                for (&x2, &y2) in at.iter().flat_map(|a| at.iter().map(move |b| (a, b))) {
                    if may_move(&point(x, y).union(&point(x2, y2)), &old, &new) {
                        continue;
                    }
                    left_out += 1;
                    let inside = |v: f64, a: f64, b: f64| a.min(b) <= v && v <= a.max(b);
                    for (&u, &v) in at.iter().flat_map(|a| at.iter().map(move |b| (a, b))) {
                        if inside(u, x, x2) && inside(v, y, y2) {
                            assert!(stays(u, v), "{u} {v} in {x} {y} to {x2} {y2}");
                        }
                    }
                }
            }
        }
        assert!(left_out > 0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
