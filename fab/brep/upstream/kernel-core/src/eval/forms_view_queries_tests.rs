
    use super::*;

    const ORTHO: Projection = Projection {
        matrix: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        origin: [10.0, 20.0],
        size: [800.0, 600.0],
    };

    #[test]
    fn projected_curve_reports_its_source_fraction() {
        let hits = curve_hits(ORTHO, [315.0, 320.0], 9.0, |t| {
            Some(Vec3::new(t - 0.5, 0.0, 0.0))
        });
        let hit = hits.first().unwrap();
        assert!((hit.fraction - 0.2625).abs() < 1e-6);
        assert!(hit.point.dist(Vec3::new(-0.2375, 0.0, 0.0)) < 1e-6);
        assert!(curve_hits(ORTHO, [315.0, 340.0], 9.0, |t| Some(Vec3::new(
            t - 0.5,
            0.0,
            0.0
        )))
        .is_empty());
    }

    #[test]
    fn projected_segment_witness_uses_clip_weights() {
        let mut perspective = ORTHO;
        perspective.matrix[2][3] = 1.0;
        perspective.matrix[3][3] = 0.0;
        let [start, end] = [Vec3::new(-1.0, 0.0, 2.0), Vec3::new(5.0, 0.0, 10.0)];
        let screen_midpoint = [410.0, 320.0];
        let hit = segment_hit(perspective, screen_midpoint, [start, end]).unwrap();
        assert_eq!(hit.distance2, 0.0);
        assert!((hit.fraction - 1.0 / 6.0).abs() < 1e-12);
        assert_eq!(perspective.screen(hit.point), Some(screen_midpoint));
        let reverse = segment_hit(perspective, screen_midpoint, [end, start]).unwrap();
        assert!(reverse.point.dist(hit.point) < 1e-12);
        let orthographic = segment_hit(ORTHO, [1_210.0, 320.0], [start, end]).unwrap();
        assert_eq!(orthographic.fraction, 0.5);
        assert_eq!(orthographic.point, Vec3::new(2.0, 0.0, 6.0));
    }

    #[test]
    fn projected_bounds_refuse_a_truncated_candidate_list() {
        let left = Bounds {
            min: Vec3::new(-0.8, -0.2, 0.0),
            max: Vec3::new(-0.4, 0.2, 0.0),
        };
        let right = Bounds {
            min: Vec3::new(0.4, -0.2, 0.0),
            max: Vec3::new(0.8, 0.2, 0.0),
        };
        let mut boxes = vec![right; 9];
        boxes.extend([left, left]);
        let index = BoundsIndex::new(boxes).unwrap();
        assert_eq!(index.candidates(ORTHO, [170.0, 320.0], 9.0, 1), None);
        assert_eq!(
            index.candidates(ORTHO, [170.0, 320.0], 9.0, 2),
            Some(vec![9, 10])
        );
        assert_eq!(
            index.candidates(ORTHO, [410.0, 320.0], 9.0, 1),
            Some(Vec::new())
        );
    }

    #[test]
    fn exact_context_ray_preserves_a_touching_support() {
        let point = Vec3::new(1.0, 0.0, 10.0);
        let view = visibility(point, Vec3::ZERO, Vec3::Z, Vec3::X * 0.01, 0.05, true).unwrap();
        assert!((view.origin + view.direction * view.context_depth).dist(point) < 1e-12);
        assert!(!occludes(
            view.origin,
            view.context_depth,
            view.context_depth
        ));
        assert!(occludes(
            view.origin,
            view.context_depth,
            view.context_depth - 1e-6
        ));
        assert!(own_surface_visible(view.depth, view.tolerance, Some(9.95)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
