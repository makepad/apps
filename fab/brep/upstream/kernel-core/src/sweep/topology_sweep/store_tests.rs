
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::context::{NotifyCallback, ALL_MARKS};
    use crate::geom::extent3d::Extent3d;
    use crate::geom::object::NotifyOperation;
    use crate::math::Vec3;
    use crate::sweep::topology_sweep::{
        engine::SweepTargets, geometry::SweepGeometry, TopologySweep, TopologySweepOptions,
    };
    use crate::sweep::trans_sweep_geometry::TranslationalSweepGeometry;
    use crate::topology::{ShellId, VertexId, VertexuseOwner};
    use std::sync::{Arc, Mutex};

    type Notices = Arc<Mutex<Vec<(NotifyOperation, ObjectRef)>>>;

    #[derive(Debug)]
    struct Log(Notices);
    impl NotifyCallback for Log {
        fn execute(
            &mut self,
            op: NotifyOperation,
            caller: ObjectRef,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
            _: Option<ObjectRef>,
        ) -> Result<()> {
            self.0.lock().unwrap().push((op, caller));
            Ok(())
        }
    }

    fn point(store: &mut SweepStore, b: BrepId, at: Vec3) -> VertexId {
        let r = store.brep(b).unwrap().infinite_region().unwrap();
        store.make_shell_vertex((b, r), at).unwrap().1 .1
    }

    fn translation() -> SweepGeometry {
        SweepGeometry::Translation(TranslationalSweepGeometry::new(Vec3::new(10.0, -4.0, 6.0)))
    }

    #[test]
    fn transform_uses_the_existing_notification_lease_and_real_curve_owner() {
        use crate::curve::line::Line;
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        let mut store = SweepStore::owned();
        let context = store.insert_kernel(Kernel::default()).unwrap();
        let body = store.create_brep(context).unwrap();
        let region = store.infinite_region(body).unwrap();
        let start = store
            .make_shell_vertex((body, region), Vec3::ZERO)
            .unwrap()
            .1
             .1;
        let curve = Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3));
        let interval = curve.natural_interval();
        let (edge, end) = store
            .make_wire_edge_vertex(
                (body, region),
                (body, start),
                curve,
                interval,
                OrientType::Same,
                Vec3::X,
            )
            .unwrap();
        let mut placement = Axis2Placement::default();
        placement.translate(Vec3::new(2.0, 3.0, 4.0));
        store.transform(body, placement).unwrap();
        let model = store.brep(body).unwrap();
        assert_eq!(model.vertex(start).unwrap().point, Vec3::new(2.0, 3.0, 4.0));
        assert_eq!(model.vertex(end.1).unwrap().point, Vec3::new(3.0, 3.0, 4.0));
        let curve = model.edge(edge.1).unwrap().curve.as_ref().unwrap();
        assert_eq!(
            curve.owner(),
            Some(store.object_ref(body, EntityRef::Edge(edge.1)).unwrap())
        );
        assert_eq!(
            curve
                .evaluate_point(store.kernel(body).unwrap(), interval.min())
                .unwrap(),
            Vec3::new(2.0, 3.0, 4.0)
        );
        assert_eq!(
            curve
                .evaluate_point(store.kernel(body).unwrap(), interval.max())
                .unwrap(),
            Vec3::new(3.0, 3.0, 4.0)
        );
    }

    #[test]
    fn real_vertex_sweep_creates_native_shell_vertex_and_notifications() {
        // Repeat with shared/distinct kernels and every initial Boolean-flag pair.
        for shared in [false, true] {
            for source_flag in [false, true] {
                for dest_flag in [false, true] {
                    if shared && source_flag != dest_flag {
                        continue;
                    }
                    let mut store = SweepStore::owned();
                    let notices = Arc::new(Mutex::new(Vec::new()));
                    let mut source_kernel = Kernel::default();
                    source_kernel.tolerances.zone_tol_3d = 0.02;
                    source_kernel.context.set_doing_boolean(source_flag);
                    source_kernel
                        .context
                        .set_user_notify_callback(Some(Box::new(Log(notices.clone()))));
                    let source_context = store.insert_kernel(source_kernel).unwrap();
                    let dest_context = if shared {
                        source_context
                    } else {
                        let mut kernel = Kernel::default();
                        kernel.tolerances.zone_tol_3d = 0.125;
                        kernel.context.set_doing_boolean(dest_flag);
                        kernel
                            .context
                            .set_user_notify_callback(Some(Box::new(Log(notices.clone()))));
                        store.insert_kernel(kernel).unwrap()
                    };
                    let source = store.create_brep(source_context).unwrap();
                    let dest = store.create_brep(dest_context).unwrap();
                    let original = point(&mut store, source, Vec3::new(1.0, 2.0, 3.0));
                    notices.lock().unwrap().clear();
                    let region = store.brep(dest).unwrap().infinite_region().unwrap();
                    let mut targets = SweepTargets {
                        vertices_same: Some(vec![Some((source, original))]),
                        ..Default::default()
                    };
                    let mut sweep = TopologySweep::new(TopologySweepOptions {
                        stitching: false,
                        ..Default::default()
                    });
                    sweep
                        .do_sweep(
                            &mut store,
                            &translation(),
                            Some(source),
                            Some((dest, region)),
                            &mut targets,
                        )
                        .unwrap();
                    let result = sweep
                        .get_to_same(Some(SweepEntity::Vertex(source, original)))
                        .unwrap();
                    let SweepEntity::Vertex(owner, v) = result else {
                        panic!("not a vertex")
                    };
                    assert_eq!(owner, dest);
                    let b = store.brep(dest).unwrap();
                    assert_eq!(b.vertices().len(), 1);
                    assert_eq!(b.shells().len(), 1);
                    let vertex = b.vertex(v).unwrap();
                    assert_eq!(vertex.point, Vec3::new(11.0, -2.0, 9.0));
                    assert_eq!(
                        vertex.tolerance,
                        store
                            .brep(source)
                            .unwrap()
                            .vertex(original)
                            .unwrap()
                            .tolerance
                    );
                    assert_eq!(
                        store.brep(source).unwrap().vertex(original).unwrap().point,
                        Vec3::new(1.0, 2.0, 3.0)
                    );
                    let shell = ShellId::from_index(0);
                    assert_eq!(b.shell(shell).unwrap().region, Some(region));
                    assert_eq!(vertex.vertexuses.len(), 1);
                    assert_eq!(
                        b.vertexuse(vertex.vertexuses[0]).unwrap().owner,
                        VertexuseOwner::Shell(Some(shell))
                    );
                    let vertex_key = store.object_ref(dest, EntityRef::Vertex(v)).unwrap();
                    assert!(notices
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|(op, _)| *op == NotifyOperation::AddToBrep));
                    assert!(store.records.contains_key(&vertex_key.key));
                    assert_ne!(
                        vertex_key,
                        store
                            .object_ref(source, EntityRef::Vertex(original))
                            .unwrap()
                    );
                    assert_eq!(
                        store.kernel(source).unwrap().context.doing_boolean(),
                        source_flag
                    );
                    assert_eq!(
                        store.kernel(dest).unwrap().context.doing_boolean(),
                        dest_flag
                    );
                    assert!(store.take_cleanup_errors().is_empty());
                }
            }
        }
    }

    /// `sweep_edges_higher` is public and runs no `tag_profile` of its own: with tagging on,
    /// a caller's untagged edge (not a silhouette edge) is the caller's input.
    #[test]
    fn a_direct_tagging_edge_sweep_refuses_an_untagged_edge_as_input() {
        use crate::curve::line::Line;
        use crate::error::sweep::SweepFailure;
        use crate::error::ErrorKind;
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let source = store.create_brep(c).unwrap();
        let dest = store.create_brep(c).unwrap();
        let start = point(&mut store, source, Vec3::ZERO);
        let source_region = store.infinite_region(source).unwrap();
        let curve = Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3));
        let interval = curve.natural_interval();
        let (edge, _) = store
            .make_wire_edge_vertex(
                (source, source_region),
                (source, start),
                curve,
                interval,
                OrientType::Same,
                Vec3::X,
            )
            .unwrap();
        let region = store.infinite_region(dest).unwrap();
        let mut sweep = TopologySweep {
            do_tagging: true,
            do_stitching: false,
            ..TopologySweep::default()
        };
        let e = sweep
            .sweep_edges_higher(&mut store, &translation(), (dest, region), &[Some(edge)])
            .unwrap_err();
        assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
        assert_eq!(
            e.sweep_failure(),
            Some(&SweepFailure::UntaggedEdge { edge: edge.1 })
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn higher_vertex_sweep_constructs_the_real_wire_and_preserves_contexts() {
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let source = store.create_brep(c).unwrap();
        let dest = store.create_brep(c).unwrap();
        let original = point(&mut store, source, Vec3::new(1., 2., 3.));
        let region = store.brep(dest).unwrap().infinite_region().unwrap();
        let mut targets = SweepTargets {
            vertices_higher: Some(vec![Some((source, original))]),
            ..Default::default()
        };
        let mut sweep = TopologySweep::new(TopologySweepOptions {
            stitching: false,
            ..Default::default()
        });
        sweep
            .do_sweep(
                &mut store,
                &translation(),
                Some(source),
                Some((dest, region)),
                &mut targets,
            )
            .unwrap();
        let Some(SweepEntity::Edge(owner, edge)) =
            sweep.get_to_higher(Some(SweepEntity::Vertex(source, original)))
        else {
            panic!("missing edge");
        };
        assert_eq!(owner, dest);
        let b = store.brep(dest).unwrap();
        assert_eq!(b.edges().len(), 1);
        assert_eq!(b.vertices().len(), 2);
        assert_eq!(b.shells().len(), 1);
        let e = b.edge(edge).unwrap();
        assert_eq!(
            b.vertex(e.vertices[0]).unwrap().point,
            Vec3::new(1., 2., 3.)
        );
        assert_eq!(
            b.vertex(e.vertices[1]).unwrap().point,
            Vec3::new(11., -2., 9.)
        );
        assert_eq!(e.edgeuses.len(), 2);
        // The append-only arena retains the initial shell's detached vertexuse.
        // Native GetVertexuses walks the live per-vertex owning lists instead.
        assert_eq!(
            b.vertices()
                .iter()
                .map(|(_, v)| v.vertexuses.len())
                .sum::<usize>(),
            2
        );
        let curve = e.curve.as_ref().unwrap();
        assert_eq!(
            curve
                .evaluate_point(store.kernel(dest).unwrap(), e.interval.mid())
                .unwrap(),
            Vec3::new(6., 0., 6.)
        );
        assert_eq!(
            curve.notify_key(),
            Some(store.curve_object((dest, edge)).unwrap().key)
        );
        assert!(!store.kernel(source).unwrap().context.doing_boolean());
    }

    #[test]
    fn body_borrows_preserve_actual_context_and_reject_aliases_and_stale_handles() {
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let a = store.create_brep(c).unwrap();
        let b = store.new_brep(a).unwrap();
        assert!(std::ptr::eq(
            store.kernel(a).unwrap(),
            store.kernel(b).unwrap()
        ));
        for (source, dest) in [(a, b), (b, a)] {
            store
                .with_breps_mut(source, dest, |k, s, d, _, _, _, env| {
                    k.tolerances.zone_tol_3d = 0.25;
                    assert!(env.context.is_some());
                    assert_ne!(s.key(), d.key());
                    d.set_editing_enabled(true);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(store.kernel(a).unwrap().tolerances.zone_tol_3d, 0.25);
        assert!(store
            .with_breps_mut(a, a, |_, _, _, _, _, _, _| Ok(()))
            .is_err());
        store.delete_brep(a);
        store.delete_brep(a);
        assert!(store.brep(a).is_err());
        let next = store.new_brep(b).unwrap();
        assert_ne!(next, a);
        assert!(store.take_cleanup_errors().is_empty());
    }

    #[test]
    fn topology_marks_tags_and_native_cleanup_share_one_record_store() {
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let a = store.create_brep(c).unwrap();
        let v = point(&mut store, a, Vec3::ZERO);
        let value = SweepEntity::Vertex(a, v);
        let mark = store.lock_mark(a, ALL_MARKS).unwrap();
        store.mark(value, mark).unwrap();
        let key = store.object_ref(a, EntityRef::Vertex(v)).unwrap().key;
        assert!(store.records[&key].is_marked(&store.kernel(a).unwrap().context, mark));
        assert!(store.is_marked(value, mark).unwrap());
        let tag = TagData {
            primary_id: 42,
            ..Default::default()
        };
        store.add_tag(value, tag).unwrap();
        assert_eq!(store.tag(value).unwrap(), Some(tag));
        let attribute = store
            .attributes(a)
            .unwrap()
            .find_attribute(key, ids::TAG)
            .unwrap();
        store.unlock_mark(a, mark).unwrap();
        assert!(!store.kernel(a).unwrap().context.is_mark_locked(mark));
        let next = store.lock_mark(a, ALL_MARKS).unwrap();
        assert!(!store.is_marked(value, next).unwrap());
        store.unlock_mark(a, next).unwrap();
        store.remove_brep(a).unwrap();
        assert!(!store.attributes.is_live(attribute));
        assert!(!store.records.contains_key(&key));
    }

    #[test]
    fn primitive_access_uses_the_same_brep_and_runs_the_planar_face_constructor() {
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let b = store.create_brep(c).unwrap();
        store
            .with_primitive_brep(b, |k, b| {
                k.context.set_doing_boolean(true);
                b.set_editing_enabled(true);
                Ok(())
            })
            .unwrap();
        assert!(store.kernel(b).unwrap().context.doing_boolean());
        assert!(store.brep(b).unwrap().editing_enabled());
        store.delete_primitive_faces(b, &[]).unwrap();
        let region = store.brep(b).unwrap().infinite_region().unwrap();
        // `SmBrep::CreatePlanarFacesWith3DCurves` runs on this B-rep: without curves
        // there is no plane, so it fails with `SM_ERR` and leaves the B-rep empty.
        let mut curves = vec![None];
        let mut output = Vec::new();
        let error = store
            .planar_faces((b, region), &mut curves, 0.01, &mut output)
            .unwrap_err();
        assert!(!error.is_unported(), "{error:?}");
        assert_eq!(curves.len(), 1);
        assert!(output.is_empty());
        assert!(store.brep(b).unwrap().face_list().is_empty());
    }

    #[test]
    fn retained_hcr_scene_has_one_owner_and_is_released_with_its_handle() {
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let original = store.create_brep(c).unwrap();
        let scene = Brep::new_with_infinite_region().unwrap();
        let hcr = Hcr::from_scene(
            store.kernel(original).unwrap(),
            scene,
            &Axis2Placement::IDENTITY,
            Extent3d::new(),
            HcrOptions {
                approx_tol_3d: 0.01,
                ang_tol_rad: 0.1,
                display_seams: false,
                display_smooth_edges: false,
            },
        );
        let id = store.retain_hcr(original, hcr).unwrap();
        assert!(std::ptr::eq(
            store.hcr_session(id).unwrap().scene_brep(),
            store.brep(id).unwrap()
        ));
        assert_eq!(store.context_of(id).unwrap(), c);
        store.delete_brep(id);
        assert!(store.hcr_session(id).is_err());
        assert!(store.contains_brep(original));
    }

    #[test]
    fn inserted_bodies_bring_their_attributes_and_taken_bodies_take_them_back() {
        // #1462: a B-rep's own attributes join the shared store under the body's
        // identities, and a taken body carries the lists of its live objects again
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let mut raw = Brep::new_with_infinite_region().unwrap();
        let shell = raw.add_shell().unwrap();
        let f = raw.add_face(shell).unwrap();
        raw.add_attribute(
            EntityRef::Face(f),
            Attribute::long(10007, 7, Behavior::Copy),
        )
        .unwrap();
        let b = store.insert_brep(c, raw).unwrap();
        let key = store.object_ref(b, EntityRef::Face(f)).unwrap().key;
        let h = store
            .attributes(b)
            .unwrap()
            .find_attribute(key, 10007)
            .unwrap();
        assert_eq!(
            store.attributes(b).unwrap().get(h).unwrap().long_value(),
            Some(7)
        );
        let back = store.take_brep(b).unwrap();
        let a = back.find_attribute(EntityRef::Face(f), 10007).unwrap();
        assert_eq!(a.long_value(), Some(7));
        assert_eq!(back.entity_attributes(EntityRef::Face(f)).len(), 1);
    }

    #[test]
    fn face_collection_observes_the_same_persistent_marks_as_native_notifications() {
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let mut raw = Brep::new_with_infinite_region().unwrap();
        let shell = raw.add_shell().unwrap();
        let f = raw.add_face(shell).unwrap();
        let b = store.insert_brep(c, raw).unwrap();
        let mark = store.lock_mark(b, ALL_MARKS).unwrap();
        let mut faces = Vec::new();
        store.collect_faces((b, f), mark, &mut faces).unwrap();
        assert_eq!(faces, vec![f]);
        assert!(store.is_marked(SweepEntity::Face(b, f), mark).unwrap());
        let key = store.object_ref(b, EntityRef::Face(f)).unwrap().key;
        assert!(store.records[&key].is_marked(&store.kernel(b).unwrap().context, mark));
        store.collect_faces((b, f), mark, &mut faces).unwrap();
        assert!(faces.is_empty());
        store.unlock_mark(b, mark).unwrap();
    }

    #[test]
    fn curve_tags_are_separate_from_topology_and_foreign_owners_are_rejected() {
        use crate::curve::line::Line;
        use crate::topology::Edge;
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let mut raw = Brep::new_with_infinite_region().unwrap();
        let v1 = raw.add_vertex(Vec3::ZERO).unwrap();
        let v2 = raw.add_vertex(Vec3::X).unwrap();
        let edge = raw
            .add_edge_record(Edge {
                curve: Some(Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3))),
                ..Edge::new([v1, v2])
            })
            .unwrap();
        let b = store.insert_brep(c, raw).unwrap();
        let curve_key = store.curve_object((b, edge)).unwrap().key;
        assert_ne!(
            curve_key,
            store.object_ref(b, EntityRef::Edge(edge)).unwrap().key
        );
        let curve_tag = TagData {
            primary_id: 11,
            ..Default::default()
        };
        let h = store
            .attributes_mut(b)
            .unwrap()
            .insert(Attribute::tag(ids::TAG, curve_tag, Behavior::Copy))
            .unwrap();
        store
            .attributes_mut(b)
            .unwrap()
            .add_attribute(curve_key, h)
            .unwrap();
        assert_eq!(store.curve_tag((b, edge)).unwrap(), Some(curve_tag));
        assert_eq!(store.tag(SweepEntity::Edge(b, edge)).unwrap(), None);
        assert!(store
            .insert_brep(c, store.brep(b).unwrap().clone_standing_for_self().unwrap())
            .is_err());
        store.remove_brep(b).unwrap();
        assert!(!store.attributes.is_live(h));
    }

    #[test]
    fn callback_scope_preserves_live_kernel_changes_and_restores_callbacks_on_error() {
        let mut store = SweepStore::owned();
        let notices = Arc::new(Mutex::new(Vec::new()));
        let mut k = Kernel::default();
        k.context
            .set_user_notify_callback(Some(Box::new(Log(notices.clone()))));
        let c = store.insert_kernel(k).unwrap();
        let b = store.create_brep(c).unwrap();
        let constructor_identity = store.object_ref(b, EntityRef::Brep(b)).unwrap();
        assert!(notices
            .lock()
            .unwrap()
            .iter()
            .any(|(op, caller)| *op == NotifyOperation::Construction
                && *caller == constructor_identity));
        let error: Result<()> = store.with_brep_mut(b, |k, b, _, env| {
            k.tolerances.zone_tol_3d = 0.3;
            k.context.set_doing_boolean(true);
            let r = b.infinite_region().unwrap();
            crate::topology::brep::p9::make_shell_vertex(b, Some(r), Vec3::ZERO, env)?;
            Err(SolidError::sm_err("injected after native allocation"))
        });
        assert!(error.is_err());
        assert_eq!(store.kernel(b).unwrap().tolerances.zone_tol_3d, 0.3);
        assert!(store.kernel(b).unwrap().context.doing_boolean());
        assert!(store
            .kernel(b)
            .unwrap()
            .context
            .user_notify_callback()
            .is_some());
        assert!(!notices.lock().unwrap().is_empty());
        assert_eq!(store.brep(b).unwrap().vertices().len(), 1);
        store
            .with_primitive_brep(b, |kernel, _| {
                assert!(kernel.context.user_notify_callback().is_some());
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn inserted_breps_record_face_tolerances_on_their_surfaces() {
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let mut raw = Brep::new_with_infinite_region().unwrap();
        let shell = raw.add_shell().unwrap();
        let face = raw.add_face(shell).unwrap();
        let record = raw.face_mut(face).unwrap();
        record.surface = Some(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)));
        record.tolerance = 2.5e-4;
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let b = store.insert_brep(c, raw).unwrap();
        let brep = store.brep(b).unwrap();
        let surface = brep.face(face).unwrap().surface.as_ref().unwrap();
        // the store owns the surface under the face: SmSurface::GetFace()->GetTolerance()
        assert_eq!(surface.face_zone_tol_3d().unwrap(), Some(2.5e-4));
    }

    #[test]
    fn axis_classification_reaches_the_native_face_boundary() {
        use crate::curve::line::Line;
        use crate::surface::plane::Plane;
        use crate::surface::surface::Surface;
        let mut raw = Brep::new_with_infinite_region().unwrap();
        let shell = raw.add_shell().unwrap();
        let face = raw.add_face(shell).unwrap();
        raw.face_mut(face).unwrap().surface =
            Some(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)));
        let mut store = SweepStore::owned();
        let c = store.insert_kernel(Kernel::default()).unwrap();
        let b = store.insert_brep(c, raw).unwrap();
        let axis = Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3));
        let result = store.axis_inside_face((b, face), &axis);
        // the face has no loops: the interval's point classification
        // (SmFace::Point3DClassify) finds it outside
        assert!(matches!(result, Ok(false)), "{result:?}");
    }

    #[test]
    fn native_curve_identity_domains_do_not_mix_attributes_across_contexts() {
        use crate::curve::line::Line;
        use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
        let mut store = SweepStore::owned();
        let mut handles = Vec::new();
        for tag_id in [41, 73] {
            let context = store.insert_kernel(Kernel::default()).unwrap();
            let body = store.create_brep(context).unwrap();
            let start = point(&mut store, body, Vec3::ZERO);
            let region = store.infinite_region(body).unwrap();
            let curve =
                Curve::from(Line::create_line_segment(3, Vec3::ZERO, Vec3::X, None).unwrap());
            let interval = curve.natural_interval();
            let (edge, _) = store
                .make_wire_edge_vertex(
                    (body, region),
                    (body, start),
                    curve,
                    interval,
                    OrientType::Same,
                    Vec3::X,
                )
                .unwrap();
            let identity = store.curve_object(edge).unwrap();
            let attributes = store.attributes_mut(body).unwrap();
            let attribute = attributes
                .insert(Attribute::tag(
                    ids::TAG,
                    TagData {
                        primary_id: tag_id,
                        ..Default::default()
                    },
                    Behavior::Copy,
                ))
                .unwrap();
            attributes.add_attribute(identity.key, attribute).unwrap();
            handles.push((edge, identity, tag_id));
        }
        assert_ne!(
            handles[0].1.key, handles[1].1.key,
            "owned contexts share a geometry sequence, not their identity domains"
        );
        for (edge, identity, tag_id) in handles {
            assert_eq!(store.curve_object(edge).unwrap(), identity);
            assert_eq!(store.curve_tag(edge).unwrap().unwrap().primary_id, tag_id);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
