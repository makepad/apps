
    use super::*;

    fn square(x: f64, size: f64) -> cad_geom::Aabb3 {
        cad_geom::Aabb3 {
            min: Vec3::new(x, 0.0, 0.0),
            max: Vec3::new(x + size, size, 0.0),
        }
    }

    #[test]
    fn coincident_boxes_use_one_sweep_representative() {
        let mut boxes = vec![square(0.0, 1.0); 50_000];
        boxes.push(square(0.5, 1.0));
        boxes.push(square(10.0, 1.0));
        let groups = groups_of_meeting(&boxes);
        assert!(groups.iter().take(50_001).all(|g| *g == groups[0]));
        assert_ne!(groups[50_001], groups[0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
