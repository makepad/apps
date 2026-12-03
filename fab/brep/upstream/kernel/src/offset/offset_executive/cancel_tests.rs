
    use super::*;
    use crate::math::det;

    fn plane(id: u32, x: f64, normal_x: f64) -> PlanarFace {
        PlanarFace {
            id: FaceId::from_index(id),
            origin: Point3::new(x, 0.0, 0.0),
            normal: Vec3::new(normal_x, 0.0, 0.0),
        }
    }

    #[test]
    fn opposite_planes_cancel_only_within_the_booleans_bound() {
        let near = det::powi(2f64, 30);
        let gap = det::powi(2f64, -20);
        let tolerance = 1e-7;
        // Within the roundoff cutoff at this magnitude, but beyond twice the tolerance.
        assert!(!opposite(
            plane(1, near, 1.0),
            plane(2, near + gap, -1.0),
            tolerance
        ));
        assert!(opposite(
            plane(1, near, 1.0),
            plane(2, near, -1.0),
            tolerance
        ));
        assert!(!opposite(plane(1, 0.0, 1.0), plane(2, 1.0, 1.0), tolerance));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
