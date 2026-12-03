
    use super::super::InsertionCurves;
    use super::*;
    use crate::blend::fillet_classification::FilletBody;
    use crate::blend::fillet_geom::p1::FilletBrep;
    use crate::curve::line::Line;
    use crate::geom::attribute::ObjectKey;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::NamingScheme;
    use crate::Kernel;

    fn box_at(k: &mut Kernel, x: f64) -> Brep {
        let mut b = create_box(k, Point3::new(x, 0.0, 0.0), 10.0, 20.0, 30.0).unwrap();
        crate::topology::brep::p3::notify_serial(&mut k.context, &mut b).unwrap();
        b
    }
    fn line_owned_by(owner: Option<ObjectRef>) -> Curve {
        let mut curve = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            3,
        ));
        let _ = curve.set_owner(owner, None);
        curve
    }

    #[test]
    fn curve_edge_walks_generated_curve_and_edgeuse_owners() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        target.set_naming(NamingScheme::Notify);
        intermediate.set_naming(NamingScheme::Notify);
        let serial = target.notify_serial().unwrap();
        let edge = target
            .edges()
            .ids()
            .find(|&e| target.edge(e).unwrap().curve.is_some())
            .unwrap();
        let (eu, eu_edge) = target
            .edgeuses()
            .iter()
            .find_map(|(eu, r)| r.edge.map(|e| (eu, e)))
            .unwrap();
        let edge_ref = topology_ref(serial, EntityRef::Edge(edge));
        let eu_ref = topology_ref(serial, EntityRef::Edgeuse(eu));
        let face = target.faces().ids().next().unwrap();
        let face_ref = topology_ref(serial, EntityRef::Face(face));
        let edge_handle = FilletObject::Topology(FilletBody::Target, EntityRef::Edge(edge));
        let eu_edge_handle = FilletObject::Topology(FilletBody::Target, EntityRef::Edge(eu_edge));

        // Operation-owned copies: A is owned by the edge use, B by A (a GenCurve
        // chain), C by the edge.
        let mut curves = InsertionCurves::default();
        let a = curves
            .insert(&mut k.context, line_owned_by(Some(eu_ref)))
            .unwrap();
        let a_curve = curves.get(a).unwrap();
        let a_ref = ObjectRef {
            type_code: a_curve.type_code(),
            key: a_curve.notify_key().unwrap(),
        };
        let b = curves
            .insert(&mut k.context, line_owned_by(Some(a_ref)))
            .unwrap();
        let c = curves
            .insert(&mut k.context, line_owned_by(Some(edge_ref)))
            .unwrap();
        let dangling = ObjectRef {
            type_code: a_ref.type_code,
            key: ObjectKey(u64::MAX),
        };
        let lost = curves
            .insert(&mut k.context, line_owned_by(Some(dangling)))
            .unwrap();

        let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        view.curves = Some(&mut curves);
        let curve_edge =
            |view: &InsertionGeometry<'_>, object| TopologyObjects::curve_edge(view, object);
        // Owned by an edge.
        assert_eq!(
            curve_edge(&view, FilletObject::InsertionCurve(c)).unwrap(),
            Some(edge_handle)
        );
        // Owned by an edge use, whose owner is its edge.
        assert_eq!(
            curve_edge(&view, FilletObject::InsertionCurve(a)).unwrap(),
            Some(eu_edge_handle)
        );
        // Owned by a curve owned by an edge use.
        assert_eq!(
            curve_edge(&view, FilletObject::InsertionCurve(b)).unwrap(),
            Some(eu_edge_handle)
        );
        // A UV trim curve named by its B-rep's naming scheme (`SetUVTrimCurve`): the
        // intermediate box has an edge use of the same index and notify identity, so
        // the name resolves only in the walked curve's own body.
        let named = Some(crate::topology::scheme_owner_identity(
            NamingScheme::Notify,
            EntityRef::Edgeuse(eu),
        ));
        assert_ne!(named, Some(eu_ref));
        view.target.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(line_owned_by(named));
        assert_eq!(
            curve_edge(&view, FilletObject::UvCurve(FilletBody::Target, eu)).unwrap(),
            Some(eu_edge_handle)
        );
        view.intermediate.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(line_owned_by(named));
        assert_eq!(
            curve_edge(&view, FilletObject::IntermediateUvCurve(eu)).unwrap(),
            Some(FilletObject::IntermediateTopology(EntityRef::Edge(
                view.intermediate.edgeuse(eu).unwrap().edge.unwrap()
            )))
        );
        // With the canonical identity the UV trim curve resolves from any body.
        view.target.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(line_owned_by(Some(eu_ref)));
        assert_eq!(
            curve_edge(&view, FilletObject::UvCurve(FilletBody::Target, eu)).unwrap(),
            Some(eu_edge_handle)
        );
        // Not owned, or owned by something that is not an edge, curve or edge use
        // (the walk stops): NULL.
        view.target.edge_mut(edge).unwrap().curve = Some(line_owned_by(Some(face_ref)));
        let edge_curve = FilletObject::Curve(FilletBody::Target, edge);
        assert_eq!(curve_edge(&view, edge_curve).unwrap(), None);
        view.target.edge_mut(edge).unwrap().curve = Some(line_owned_by(None));
        assert_eq!(curve_edge(&view, edge_curve).unwrap(), None);
        // A curve link no insertion object holds, and an edge no insertion body
        // holds, are broken handles, not missing ports.
        let error = curve_edge(&view, FilletObject::InsertionCurve(lost)).unwrap_err();
        assert!(!error.is_unported());
        let foreign_edge = ObjectRef {
            type_code: edge_ref.type_code,
            key: ObjectKey(u64::MAX),
        };
        view.target.edge_mut(edge).unwrap().curve = Some(line_owned_by(Some(foreign_edge)));
        let error = curve_edge(&view, edge_curve).unwrap_err();
        assert!(!error.is_unported());
    }

    #[test]
    fn face_surface_owner_queries_follow_get_face_and_get_owner() {
        let mut k = Kernel::default();
        let mut target = box_at(&mut k, 0.0);
        let mut intermediate = box_at(&mut k, 100.0);
        let mut pseudo = FilletBrep::new();
        *pseudo.brep_mut() = box_at(&mut k, 200.0);
        let serial = intermediate.notify_serial().unwrap();
        let face = intermediate.faces().ids().next().unwrap();
        let vertex = intermediate.vertices().ids().next().unwrap();
        let mut view = InsertionGeometry::new(&mut target, &mut pseudo, &mut intermediate).unwrap();
        let surface = FilletObject::FaceSurface(InsertionBody::Intermediate, face);
        let face_handle = FilletObject::IntermediateTopology(EntityRef::Face(face));
        let vertex_handle = FilletObject::IntermediateTopology(EntityRef::Vertex(vertex));
        let set_owner = |view: &mut InsertionGeometry<'_>, owner| {
            view.intermediate
                .face_mut(face)
                .unwrap()
                .surface
                .as_mut()
                .unwrap()
                .set_owner(owner);
        };
        set_owner(&mut view, Some(topology_ref(serial, EntityRef::Face(face))));
        assert_eq!(
            TopologyObjects::surface_face(&view, surface).unwrap(),
            Some(face_handle)
        );
        assert_eq!(
            TopologyObjects::surface_owner(&view, surface).unwrap(),
            Some(face_handle)
        );
        // An owner of another kind: GetFace stops, GetOwner returns it.
        set_owner(
            &mut view,
            Some(topology_ref(serial, EntityRef::Vertex(vertex))),
        );
        assert_eq!(TopologyObjects::surface_face(&view, surface).unwrap(), None);
        assert_eq!(
            TopologyObjects::surface_owner(&view, surface).unwrap(),
            Some(vertex_handle)
        );
        set_owner(&mut view, None);
        assert_eq!(TopologyObjects::surface_face(&view, surface).unwrap(), None);
        assert_eq!(
            TopologyObjects::surface_owner(&view, surface).unwrap(),
            None
        );
        // An owner no insertion body holds is a broken face slot, not a missing port.
        set_owner(
            &mut view,
            Some(ObjectRef {
                type_code: -123,
                key: ObjectKey(u64::MAX),
            }),
        );
        assert!(!TopologyObjects::surface_face(&view, surface)
            .unwrap_err()
            .is_unported());
        assert!(!TopologyObjects::surface_owner(&view, surface)
            .unwrap_err()
            .is_unported());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
