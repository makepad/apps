
    use super::*;
    use crate::kernel::Kernel;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;

    #[test]
    fn a_box_is_intact_and_a_stale_end_pair_is_reported() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 2.0, 3.0).unwrap();
        b.refresh_cached_topology();
        check(&b).unwrap();
        let (e, rec) = b.edges().iter().next().unwrap();
        let swapped = [rec.vertices[1], rec.vertices[0]];
        b.edge_mut(e).unwrap().vertices = swapped;
        assert!(matches!(
            check(&b),
            Err(SolidError::NotFound {
                entity: EntityRef::Edge(_),
                ..
            })
        ));
        b.refresh_cached_topology();
        check(&b).unwrap();
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
