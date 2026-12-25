
    use super::*;

    fn seg(a: [f64; 2], b: [f64; 2]) -> Curve2 {
        Curve2::Spline {
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
        }
    }

    /// An outer loop whose last pcurve ends an ulp off the anchor is inside the segment from it.
    #[test]
    fn an_outer_loop_ending_an_ulp_off_the_anchor_is_inside() {
        let ulp = f64::from_bits(0.1f64.to_bits() + 1);
        let outer = vec![
            seg([0.1, 0.2], [0.9, 0.2]),
            seg([0.9, 0.2], [0.9, 0.8]),
            seg([0.9, 0.8], [0.1, 0.8]),
            seg([0.1, 0.8], [ulp, 0.2]),
        ];
        segment_inside(&[outer], [0.1, 0.2], [0.5, 0.5]).unwrap();
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
