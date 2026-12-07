
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn grid(rows: u32, cols: u32) -> Vec<Point3> {
        let mut v = Vec::new();
        for i in 0..rows {
            for j in 0..cols {
                v.push(p(f64::from(i), f64::from(j), f64::from(i * j) * 0.1));
            }
        }
        v
    }

    #[test]
    fn create_surface_checks_the_net() {
        assert!(matches!(
            create_surface(&grid(4, 4), 4, 5),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_surface(&grid(3, 4), 3, 4),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            create_surface(&[], u64::MAX, 2),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(create_surface(&grid(5, 7), 5, 7).is_ok());
    }

    #[test]
    fn corner_surface_and_offset() {
        let k = Kernel::default();
        let s = create_surface_from_corner_points(
            p(0.0, 0.0, 0.0),
            p(10.0, 0.0, 0.0),
            p(0.0, 10.0, 0.0),
            p(10.0, 10.0, 0.0),
        )
        .unwrap();
        let off = create_offset_surface(&k, &Surface::from(s), 2.0).unwrap();
        let pt = off
            .evaluate_point(&k, crate::geom::vector2d::Point2::new(0.5, 0.5))
            .unwrap();
        assert!((pt.z.abs() - 2.0).abs() < 1.0e-6);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
