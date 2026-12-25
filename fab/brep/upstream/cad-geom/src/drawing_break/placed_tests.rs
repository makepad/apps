
    use super::*;
    use crate::drawing_break::Band;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn placement_and_map_refuse_invalid_raw_scales() {
        for factor in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
            assert!(Placement::new(Vec2::ZERO, factor).is_err());
            assert!(BreakMap::new(-FRAC_PI_2, Vec2::new(1.0, 0.0), factor, &[], 100.0).is_err());
        }
    }

    #[test]
    fn offset_paper_frame_preserves_oblique_rail_alignment_at_half_scale() {
        let frame = Placement::new(Vec2::new(11.0, -9.0), 0.5).unwrap();
        let normal_component = std::f64::consts::FRAC_1_SQRT_2;
        let band = Band {
            start: 20.0 * normal_component,
            end: 60.0 * normal_component,
            gap_mm: 3.0,
        };
        let map = BreakMap::new(
            -std::f64::consts::FRAC_PI_4,
            Vec2::new(1.0, 0.0),
            0.5,
            &[band],
            1000.0,
        )
        .unwrap();
        for y in [0.0, 8.0] {
            let model = Vec2::new(80.0, y);
            let shortened = paper_point(&frame, &map, frame.on_paper(model))
                .unwrap()
                .unwrap();
            assert!(shortened.distance(Vec2::new(34.0, -9.0 + y * 0.5)) < 1e-12);
            let restored = model_point(&frame, Some(&map), shortened).unwrap().unwrap();
            assert!(restored.distance(model) < 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
