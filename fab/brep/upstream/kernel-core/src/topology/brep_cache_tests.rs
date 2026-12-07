
    use super::*;

    #[test]
    fn solver_adapter_uses_caller_owner_chain_and_brep_identity() {
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::geom::attribute::ObjectKey;
        use crate::intersect::topology_solver::p1::TopologyObjects;
        use crate::math::Point3;
        use crate::topology::{BrepId, Edge, Vertex};

        let mut b = Brep::new();
        let a = b.add_vertex_record(Vertex::default()).unwrap();
        let z = b.add_vertex_record(Vertex::default()).unwrap();
        let e = b.add_edge_record(Edge::new([a, z])).unwrap();
        let keys = |o| {
            let mut key = arena_identity(o);
            key.key.0 += 1000000000;
            key
        };
        let generated = object::ObjectRef {
            type_code: crate::curve::curve::p2::TYPE,
            key: ObjectKey(500),
        };
        let edgeuse = object::ObjectRef {
            type_code: crate::topology::edgeuse::p1::TYPE,
            key: ObjectKey(600),
        };
        let owner_of = |o| {
            if o == generated {
                Some(edgeuse)
            } else if o == edgeuse {
                Some(keys(CacheObject::Edge(e)))
            } else {
                None
            }
        };
        let mut curve = Curve::from(
            Line::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0), None).unwrap(),
        );
        curve.set_owner(Some(generated), None);
        b.edge_mut(e).unwrap().curve = Some(curve);
        let cache = BrepCache::new(BREP_TYPE).unwrap();
        let brep_id = BrepId::from_index(7);
        let mut objects = BrepObjects {
            preparation: None,
            brep: &b,
            brep_id,
            cache: Some(&cache),
            keys: &keys,
            owner_of: &owner_of,
        };
        assert_eq!(
            objects.curve_edge(CacheObject::Curve(e)).unwrap(),
            Some(CacheObject::Edge(e))
        );
        assert_eq!(
            objects.shape_member(CacheObject::Edge(e)),
            object::ShapeMember::Edge((brep_id, e))
        );
        objects.keys = &arena_identity;
        assert!(matches!(
            objects.curve_edge(CacheObject::Curve(e)),
            Err(SolidError::PortInvariant { .. })
        ));
    }

    #[test]
    fn initialization_contract_and_atomic_build_failure() {
        let k = Kernel::default();
        assert!(
            BrepCache::<CacheObject>::new(0).is_err_and(|e| e.upstream_status() == Some(1001)
                && e.topology_failure() == Some(&TopologyFailure::CacheTargetNotBrep))
        );
        let mut cache = BrepCache::new(BREP_TYPE).unwrap();
        assert!(cache.vertex_tree().is_none());
        let b = Brep::new();
        assert!(matches!(
            cache.resize_trees(&k, &b, &[], &[], &[], &arena_identity, &|_| None),
            Err(SolidError::PortInvariant { .. })
        ));
        // an edge without curve fails the build after the B-rep box, leaving no tree
        let mut open = Brep::new();
        let v0 = open.add_vertex(crate::math::Point3::ZERO).unwrap();
        let v1 = open
            .add_vertex(crate::math::Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        open.add_edge(v0, v1).unwrap();
        assert!(cache
            .build_trees(&k, CacheSource::Brep(&open), |o| o, &arena_identity)
            .is_err_and(|e| e.upstream_status() == Some(1006)
                && e.topology_failure() == Some(&TopologyFailure::EdgeWithoutCurve)));
        assert!(
            cache.vertex_tree().is_none()
                && cache.curve_tree().is_none()
                && cache.surface_tree().is_none()
        );
        // an empty B-rep builds (its box is the inside-out empty box)
        let mut empty = BrepCache::new(BREP_TYPE).unwrap();
        empty
            .build_trees(&k, CacheSource::Brep(&b), |o| o, &arena_identity)
            .unwrap();
        assert!(empty.vertex_tree().is_some());
        let p = PolyBrep::new(&k, 1e-6);
        assert!(matches!(
            cache.build_trees(&k, CacheSource::PolyBrep(&p), |o| o, &arena_identity),
            Err(SolidError::PortInvariant { .. })
        ));
    }

    #[test]
    fn resize_retains_object_identity_and_rejects_dangling_ids() {
        let k = Kernel::default();
        let mut p = PolyBrep::new(&k, 1e-6);
        let v = p.add_vertex(&k, crate::math::Point3::ZERO, 1e-6).unwrap();
        let mut cache = make_brep_cache(&k, CacheSource::PolyBrep(&p), &arena_identity).unwrap();
        assert!(matches!(
            cache.build_trees(&k, CacheSource::PolyBrep(&p), |o| o, &arena_identity),
            Err(SolidError::PortInvariant { .. })
        ));
        let mut b = Brep::new();
        let extra = b
            .add_vertex_record(crate::topology::Vertex {
                point: crate::math::Point3::new(100.0, 0.0, 0.0),
                tolerance: 0.25,
                ..crate::topology::Vertex::default()
            })
            .unwrap();
        cache
            .resize_trees(&k, &b, &[], &[], &[extra], &arena_identity, &|_| None)
            .unwrap();
        let t = cache.vertex_tree().unwrap();
        let list = t.object_list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(
            t.list(list[0]).unwrap().object,
            Some(CacheObject::PolyVertex(v))
        );
        assert!(t.node(t.top_node().unwrap()).unwrap().bbox.max().x >= 125.0);
        assert!(matches!(
            cache.resize_trees(
                &k,
                &b,
                &[],
                &[],
                &[VertexId::from_index(u32::MAX)],
                &arena_identity,
                &|_| None,
            ),
            Err(SolidError::NotFound { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
