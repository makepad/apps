
    use std::f64::consts::{FRAC_PI_2, PI};

    use super::*;
    use crate::prism::profile::Seg2;

    /// A zone's box answers sooner only for a hole that keeps clear of the zone's region: on a
    /// stadium, whose arcs reach past their ends, no disk the box clears overlaps the region, and a
    /// disk past an arc's ends but within reach of its curve is not cleared.
    #[test]
    fn a_zones_box_clears_only_holes_clear_of_its_region() {
        let stadium = Region2 {
            outer: Loop2 {
                segs: vec![
                    Seg2::Line {
                        a: Vec2::new(0.0, -3.0),
                        b: Vec2::new(10.0, -3.0),
                    },
                    Seg2::Arc {
                        center: Vec2::new(10.0, 0.0),
                        radius: 3.0,
                        start: -FRAC_PI_2,
                        sweep: PI,
                    },
                    Seg2::Line {
                        a: Vec2::new(10.0, 3.0),
                        b: Vec2::new(0.0, 3.0),
                    },
                    Seg2::Arc {
                        center: Vec2::new(0.0, 0.0),
                        radius: 3.0,
                        start: FRAC_PI_2,
                        sweep: PI,
                    },
                ],
            },
            holes: Vec::new(),
        };
        let b = loop_box(&stadium.outer);
        let mut cleared = 0;
        for i in -16..=36 {
            for j in -16..=16 {
                let c = Vec2::new(f64::from(i) * 0.5, f64::from(j) * 0.5);
                for r in [0.5, 2.0] {
                    if clear_of_box(&b, c, r) {
                        cleared += 1;
                        assert!(!overlaps(&stadium, c, r), "{c:?} {r}");
                    }
                }
            }
        }
        assert!(cleared > 0);
        // Past the right arc's ends (x = 10) but within 2 of its curve (x = 13).
        let c = Vec2::new(14.5, 0.0);
        assert!(!clear_of_box(&b, c, 2.0));
        assert!(overlaps(&stadium, c, 2.0));
        assert!(clear_of_box(&b, Vec2::new(17.0, 0.0), 2.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
