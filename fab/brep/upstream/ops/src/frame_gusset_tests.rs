
    #![allow(clippy::unwrap_used)]
    use super::*;
    use solidcore_record::Vec2;

    const IDENTITY: [[f64; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    #[test]
    fn a_supports_data_makes_it_again_and_no_material_is_refused() {
        let frames = SupportFrames {
            plane: Plane::XY,
            source: Plane::XY,
            to_source: IDENTITY,
            to_author: IDENTITY,
            tolerance: 1e-6,
        };
        let p = Vec2::new;
        let corners = [p(0.0, 0.0), p(40.0, 0.0), p(40.0, 30.0), p(0.0, 30.0)];
        let square: Vec<Seg2> = (0..4)
            .map(|k| Seg2::Line {
                a: corners[k],
                b: corners[(k + 1) % 4],
            })
            .collect();
        let made = support(&frames, &[vec![square.clone()]]).unwrap();
        let data = made.data();
        assert_eq!(data.frames, frames);
        assert_eq!(data.regions.len(), 1);
        assert_eq!(Support::from_data(&data).unwrap().data(), data);
        let empty = SupportData {
            frames,
            regions: Vec::new(),
        };
        assert!(Support::from_data(&empty).is_err());
        // a NaN tolerance is refused, making a support or taking one back
        let nan = SupportFrames {
            tolerance: f64::NAN,
            ..frames
        };
        assert!(support(&nan, &[vec![square]]).is_err());
        let bad = SupportData {
            frames: nan,
            ..data
        };
        assert!(Support::from_data(&bad).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
