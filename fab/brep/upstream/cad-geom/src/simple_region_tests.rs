
    use super::*;
    use crate::det::DetMath;

    fn square(x: f64, y: f64, s: f64) -> Loop2 {
        Loop2::polygon(&[
            Vec2::new(x, y),
            Vec2::new(x + s, y),
            Vec2::new(x + s, y + s),
            Vec2::new(x, y + s),
        ])
    }

    fn region(outer: Loop2, holes: Vec<Loop2>) -> Region2 {
        Region2 { outer, holes }
    }

    /// Simple regions of lines and whole circles are proven; a crossing, a hole outside the
    /// outer loop or inside another hole, a boundary nearer than the gap, a fold, a short line,
    /// an open chain and a partial arc are not.
    #[test]
    fn simple_regions_are_proven_and_others_are_not() {
        let gap = simple_region_gap(10.0);
        let hole = Loop2::circle(Vec2::new(5.0, 5.0), 2.0).reversed();
        assert!(proven_simple(&region(square(0.0, 0.0, 10.0), vec![]), gap));
        assert!(proven_simple(
            &region(Loop2::circle(Vec2::new(1.0, 2.0), 3.0), vec![]),
            gap
        ));
        assert!(proven_simple(
            &region(square(0.0, 0.0, 10.0), vec![hole.clone()]),
            gap
        ));
        assert!(proven_simple(
            &region(
                Loop2::circle(Vec2::ZERO, 5.0),
                vec![square(-1.0, -1.0, 2.0).reversed()]
            ),
            gap
        ));
        assert!(proven_simple(
            &region(
                square(0.0, 0.0, 10.0),
                vec![
                    square(1.0, 1.0, 2.0).reversed(),
                    square(5.0, 5.0, 2.0).reversed()
                ]
            ),
            gap
        ));
        // a 48-gon, as a peg is drawn
        let gon: Vec<Vec2> = (0..48)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 48.0;
                Vec2::new(2.0 * t.det_cos(), 2.0 * t.det_sin())
            })
            .collect();
        assert!(proven_simple(&region(Loop2::polygon(&gon), vec![]), gap));
        // a bow tie crosses itself
        let bow = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 10.0),
        ]);
        assert!(!proven_simple(&region(bow, vec![]), gap));
        // a hole crossing the outer loop, outside it, inside another hole, too near it
        assert!(!proven_simple(
            &region(
                square(0.0, 0.0, 10.0),
                vec![Loop2::circle(Vec2::new(9.0, 5.0), 2.0)]
            ),
            gap
        ));
        assert!(!proven_simple(
            &region(
                square(0.0, 0.0, 10.0),
                vec![Loop2::circle(Vec2::new(20.0, 5.0), 2.0)]
            ),
            gap
        ));
        assert!(!proven_simple(
            &region(
                square(0.0, 0.0, 10.0),
                vec![square(1.0, 1.0, 6.0), square(2.0, 2.0, 1.0)]
            ),
            gap
        ));
        assert!(!proven_simple(
            &region(
                square(0.0, 0.0, 10.0),
                vec![Loop2::circle(Vec2::new(5.0, 5.0), 5.0 - gap / 2.0)]
            ),
            gap
        ));
        // two sides nearer than the gap: a slot narrower than it
        let slot = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 5.0),
            Vec2::new(5.0, 5.0),
            Vec2::new(5.0, 0.0 + gap / 2.0),
            Vec2::new(4.0, gap / 2.0),
            Vec2::new(4.0, 5.0),
            Vec2::new(0.0, 5.0),
        ]);
        assert!(!proven_simple(&region(slot, vec![]), gap));
        // a spike folding back on itself
        let spike = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 1e-6),
            Vec2::new(0.0, 10.0),
        ]);
        assert!(!proven_simple(&region(spike, vec![]), gap));
        // a line shorter than the gap
        let short = Loop2::polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, gap / 2.0),
            Vec2::new(0.0, 10.0),
        ]);
        assert!(!proven_simple(&region(short, vec![]), gap));
        // an open chain
        let mut open = square(0.0, 0.0, 10.0);
        if let Some(Seg2::Line { b, .. }) = open.segs.last_mut() {
            *b = Vec2::new(0.0, 0.5);
        }
        assert!(!proven_simple(&region(open, vec![]), gap));
        // a partial arc is not proven (the solid is checked instead)
        let d = Loop2 {
            segs: vec![
                Seg2::Line {
                    a: Vec2::new(-1.0, 0.0),
                    b: Vec2::new(1.0, 0.0),
                },
                Seg2::Arc {
                    center: Vec2::ZERO,
                    radius: 1.0,
                    start: 0.0,
                    sweep: std::f64::consts::PI,
                },
            ],
        };
        assert!(!proven_simple(&region(d, vec![]), gap));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
