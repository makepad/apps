
    use super::*;
    use crate::kernel::Kernel;

    #[test]
    fn equal_local_ids_do_not_alias_between_actual_bodies_or_roles() {
        let mut k = Kernel::default();
        let target =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 20.0, 30.0)
                .unwrap();
        let pseudo = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(100.0, 0.0, 0.0),
            10.0,
            20.0,
            30.0,
        )
        .unwrap();
        let edge = target.edges().ids().next().unwrap();
        assert_eq!(Some(edge), pseudo.edges().ids().next());
        let source = FilletClassObject::Curve(FilletBody::Pseudo, edge);
        let boundary = FilletClassObject::Curve(FilletBody::Target, edge);
        let topology = FilletClassObject::Topology(FilletBody::Target, EntityRef::Edge(edge));
        assert_ne!(source, boundary);
        assert_ne!(boundary, topology);
        assert_eq!(topology.target_entity().unwrap(), EntityRef::Edge(edge));
        assert!(source.target_entity().is_err());
        assert!(
            FilletClassObject::Topology(FilletBody::Pseudo, EntityRef::Edge(edge))
                .target_entity()
                .is_err()
        );
        assert!(source.legacy().is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
