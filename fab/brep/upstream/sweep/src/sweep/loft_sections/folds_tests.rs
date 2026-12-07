
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    /// A circle of radius `r` about the origin as four quarter arcs, counter-clockwise, or
    /// clockwise when `back`.
    fn circle(r: f64, back: bool) -> Traced {
        let sweep = if back { -FRAC_PI_2 } else { FRAC_PI_2 };
        let segs: Vec<Seg2> = (0..4)
            .map(|k| Seg2::Arc {
                center: Vec2::new(0.0, 0.0),
                radius: r,
                start: f64::from(k) * sweep,
                sweep,
            })
            .collect();
        Traced {
            from: (0..4).map(|i| vec![i]).collect(),
            hard: vec![true, false, false, false],
            marks: Vec::new(),
            segs,
        }
    }

    fn at(z: f64) -> Placed {
        Placed {
            origin: Vec3::new(0.0, 0.0, z),
            x: Vec3::new(1.0, 0.0, 0.0),
            y: Vec3::new(0.0, 1.0, 0.0),
        }
    }

    /// Two circles wound alike pair points whose tangents agree: a cone's walls, no fold. Wound
    /// opposite ways, every paired tangent points back along the other (the angle between the
    /// walls' normals is half a turn all round): they fold, and no start of the second keeps
    /// them from it, since every start pairs opposite tangents.
    #[test]
    fn circles_wound_alike_do_not_fold_and_wound_apart_fold_from_every_start() {
        let joins = [false, true, true, true];
        let (a, b) = (circle(10.0, false), circle(20.0, false));
        assert!(!walls_fold(&a, &at(0.0), &b, &at(30.0), &joins));
        assert_eq!(unfolded_start(&a, &at(0.0), &b, &at(30.0), (0, 0.0)), None);
        let turned = circle(20.0, true);
        assert!(walls_fold(&a, &at(0.0), &turned, &at(30.0), &joins));
        assert_eq!(
            unfolded_start(&a, &at(0.0), &turned, &at(30.0), (0, 0.0)),
            None
        );
    }

    /// A circle against a circle a quarter turn on: from the start opposite the first's, the
    /// walls are a cone turned half a turn, which folds at its waist; the start that pairs like
    /// points (a quarter of the run on from the second's own) does not fold.
    #[test]
    fn a_start_half_way_round_folds_and_the_start_that_pairs_like_points_does_not() {
        let a = circle(10.0, false);
        let mut b = circle(20.0, false);
        b.rotate_left(2);
        let joins = [false, true, true, true];
        assert!(walls_fold(&a, &at(0.0), &b, &at(30.0), &joins));
        let (e, t) = unfolded_start(&a, &at(0.0), &b, &at(30.0), (0, 0.0)).unwrap();
        assert!(e == 2 && t.abs() < 1e-9, "{e} {t}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
