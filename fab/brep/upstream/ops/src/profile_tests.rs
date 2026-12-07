
    use super::{seg_spans, Seg2, Vec2};

    /// A whole turn's spans are four quarter-turn conics, each middle weight `cos(π/4)`, ending
    /// where the next starts.
    #[test]
    fn a_whole_arc_is_four_quarter_turn_conics() {
        let arc = |sweep: f64| Seg2::Arc {
            center: Vec2::new(50.0, 30.0),
            radius: 10.0,
            start: 0.0,
            sweep,
        };
        let spans = seg_spans(&arc(std::f64::consts::TAU)).unwrap();
        assert_eq!(spans.len(), 4);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        for (s, next) in spans.iter().zip(spans.iter().cycle().skip(1)) {
            assert_eq!(s.len(), 3);
            assert!((s[1][2] - w).abs() <= 1e-15, "{s:?}");
            let (end, start) = (s[2], next[0]);
            assert!((end[0] - start[0]).abs() <= 1e-12 && (end[1] - start[1]).abs() <= 1e-12);
        }
        assert!(seg_spans(&arc(3.0 * std::f64::consts::TAU)).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
