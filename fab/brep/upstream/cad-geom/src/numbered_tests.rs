
    use super::*;
    use cad_values::Vec2;

    /// A cubic arriving at (3, 0) along (1, 1), and three that start there: along (2, 2), the same
    /// way; along (1, 0.9), a corner; and along (-1, -1), back the way it came. One starting 0.1
    /// away does not carry on, whichever way it runs.
    #[test]
    fn a_cubic_carries_on_smoothly_only_the_way_the_last_one_ran() {
        let v = Vec2::new;
        let from = |a: Vec2, d: Vec2| Seg2::Cubic {
            p0: a,
            p1: a + d,
            p2: a + d * 2.0,
            p3: a + v(5.0, 0.0),
        };
        let s = Seg2::Cubic {
            p0: v(0.0, 0.0),
            p1: v(1.0, -1.0),
            p2: v(2.0, -1.0),
            p3: v(3.0, 0.0),
        };
        let end = v(3.0, 0.0);
        assert!(continues_smoothly(&s, &from(end, v(2.0, 2.0))));
        assert!(!continues_smoothly(&s, &from(end, v(1.0, 0.9))));
        assert!(!continues_smoothly(&s, &from(end, v(-1.0, -1.0))));
        assert!(!continues_smoothly(&s, &from(v(3.1, 0.0), v(1.0, 1.0))));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
