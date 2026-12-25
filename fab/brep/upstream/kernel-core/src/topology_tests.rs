
    use super::*;
    use crate::math::Vec3;

    /// The write stamps hold through reads and move on every write: an accessor's
    /// mutable borrow (even one that changes nothing), a setter, a new record, a rollback
    /// put back in place; a copy never shares the body's stamps.
    #[test]
    fn write_stamps_move_on_every_write_and_only_then() {
        let mut k = crate::kernel::Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let start = b.write_stamps();
        let e = b.edge_list()[0];
        let f = b.face_list()[0];
        assert!(b.edge(e).unwrap().curve.is_some());
        assert!(b.face(f).unwrap().surface.is_some());
        assert_eq!(b.edges().iter().count(), 12);
        assert_eq!(b.write_stamps(), start, "a read moved the stamps");

        let writes: [&dyn Fn(&mut Brep); 4] = [
            &|b| {
                let _ = b.edge_mut(e).unwrap();
            },
            &|b| b.set_tolerance(b.tolerance()),
            &|b| {
                b.add_vertex(Point3::new(5.0, 5.0, 5.0)).unwrap();
            },
            &|b| {
                let saved = b.snapshot().unwrap();
                b.restore(saved);
            },
        ];
        for (i, write) in writes.iter().enumerate() {
            let before = b.write_stamps();
            write(&mut b);
            assert_ne!(b.write_stamps(), before, "write {i} kept the stamps");
        }
        let copy = b.clone_standing_for_self().unwrap();
        assert_ne!(copy.write_stamps(), b.write_stamps());
    }

    #[test]
    fn surface_owner_cleared_scopes_nest() {
        let mut b = Brep::new();
        let (f, g) = (FaceId::from_index(0), FaceId::from_index(1));
        assert!(!b.is_surface_owner_cleared(f));
        b.begin_surface_owner_cleared(f);
        b.begin_surface_owner_cleared(f);
        b.end_surface_owner_cleared(f);
        assert!(b.is_surface_owner_cleared(f));
        assert!(!b.is_surface_owner_cleared(g));
        b.end_surface_owner_cleared(f);
        assert!(!b.is_surface_owner_cleared(f));
        // an unmatched end is a no-op
        b.end_surface_owner_cleared(g);
        assert!(!b.is_surface_owner_cleared(g));
    }

    #[test]
    fn copy_standing_for_the_brep_keeps_geometry_owners() {
        use crate::curve::line::Line;
        use crate::geom::object::ObjectRef;
        use crate::surface::plane::Plane;
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let (v0, v1) = (
            b.add_vertex(Vec3::ZERO).unwrap(),
            b.add_vertex(Vec3::X).unwrap(),
        );
        let e = b.add_edge(v0, v1).unwrap();
        let f = b.add_face(s).unwrap();
        let edge_owner = ObjectRef {
            type_code: edge::TYPE,
            key: ObjectKey(u64::from(e.index())),
        };
        let face_owner = ObjectRef {
            type_code: face::p2::TYPE,
            key: ObjectKey(u64::from(f.index())),
        };
        let mut curve =
            Curve::from(Line::create_line_segment(3, Vec3::ZERO, Vec3::X, None).unwrap());
        let _ = curve.set_owner(Some(edge_owner), None);
        b.edge_mut(e).unwrap().curve = Some(curve);
        let mut surface = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            crate::math::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        surface.set_owner(Some(face_owner));
        b.face_mut(f).unwrap().surface = Some(surface);

        // the arena copy (the geometry's copy constructor) resets the owners
        let plain = b.copy(false);
        assert_eq!(plain.edge(e).unwrap().curve.as_ref().unwrap().owner(), None);
        assert_eq!(
            plain.face(f).unwrap().surface.as_ref().unwrap().owner(),
            None
        );
        // the copy standing for the B-rep keeps them
        let copy = b.clone_standing_for_self().unwrap();
        assert_eq!(
            copy.edge(e).unwrap().curve.as_ref().unwrap().owner(),
            Some(edge_owner)
        );
        assert_eq!(
            copy.face(f).unwrap().surface.as_ref().unwrap().owner(),
            Some(face_owner)
        );
    }

    #[test]
    fn build_single_triangle_face() {
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let v: Vec<VertexId> = [Vec3::ZERO, Vec3::X, Vec3::Y]
            .into_iter()
            .map(|p| b.add_vertex(p).unwrap())
            .collect();
        let e0 = b.add_edge(v[0], v[1]).unwrap();
        let e1 = b.add_edge(v[1], v[2]).unwrap();
        let e2 = b.add_edge(v[0], v[2]).unwrap();
        let f = b.add_face(s).unwrap();
        let uses = vec![
            LoopEdge {
                edge: e0,
                forward: true,
            },
            LoopEdge {
                edge: e1,
                forward: true,
            },
            LoopEdge {
                edge: e2,
                forward: false,
            },
        ];
        let l = b.add_loop(f, uses).unwrap();

        assert_eq!(b.vertices().len(), 3);
        assert_eq!(b.edges().ids().collect::<Vec<_>>(), vec![e0, e1, e2]);
        assert_eq!(b.face(f).unwrap().loops, vec![l]);
        assert_eq!(b.shell(s).unwrap().faces, vec![f]);
        assert_eq!(b.loop_(l).unwrap().face, f);
        assert_eq!(b.vertex(v[1]).unwrap().point, Vec3::X);
        assert_eq!(b.edge(e2).unwrap().vertices, [v[0], v[2]]);
        let (first_id, first) = b.vertices().iter().next().unwrap();
        assert_eq!((first_id, first.point), (v[0], Vec3::ZERO));
    }

    #[test]
    fn errors_name_operation_and_entity() {
        let mut b = Brep::new();
        let missing = VertexId::from_index(3);
        let err = b.add_edge(missing, missing).unwrap_err();
        assert_eq!(err.operation(), "topology::Brep::add_edge");
        assert_eq!(err.entity(), Some(EntityRef::Vertex(missing)));
        assert!(b.face(FaceId::from_index(0)).is_err());

        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        let v0 = b.add_vertex(Vec3::ZERO).unwrap();
        let v1 = b.add_vertex(Vec3::X).unwrap();
        let e = b.add_edge(v0, v1).unwrap();
        let open = vec![LoopEdge {
            edge: e,
            forward: true,
        }];
        assert!(matches!(
            b.add_loop(f, open),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(b.add_loop(f, Vec::new()).is_err());
        assert!(b.loops().is_empty());
    }

    /// [`Brep::with_rollback_on_write`]: a run that only reads takes no snapshot and leaves
    /// the B-rep; a refused or panicking run that wrote is put back to the B-rep that came in
    /// (the snapshot taken at its first write, before it); a kept one keeps its writes.
    #[test]
    fn a_rollback_on_write_snapshots_at_the_first_write_only() {
        let start = || {
            let mut b = Brep::new();
            b.add_vertex(Vec3::ZERO).unwrap();
            b
        };
        let value = |b: &Brep| format!("{:?}", b.snapshot().unwrap());
        let before = value(&start());
        let mut b = start();
        let read = b.with_rollback_on_write(|e| Ok((e.vertices().len(), e.wrote())), |_| false);
        assert_eq!(read.unwrap(), (1, false));
        assert_eq!(value(&b), before);
        for keep in [false, true] {
            let mut b = start();
            let wrote = b.with_rollback_on_write(
                |mut e| {
                    let n = e.vertices().len();
                    e.edit()?.add_vertex(Vec3::X)?;
                    let mut inner = e.reborrow();
                    inner.edit()?.add_vertex(Vec3::Y)?;
                    Ok((n, inner.wrote()))
                },
                |_| keep,
            );
            assert_eq!(wrote.unwrap(), (1, true));
            assert_eq!(b.vertices().len(), if keep { 3 } else { 1 });
            if !keep {
                assert_eq!(value(&b), before);
            }
        }
        let mut b = start();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = b.with_rollback_on_write(
                |mut e| -> Result<()> {
                    e.edit()?.add_vertex(Vec3::X)?;
                    panic!("mid edit")
                },
                |_| true,
            );
        }));
        assert!(panicked.is_err());
        assert_eq!(value(&b), before);
        // a plain lend writes in place, with no snapshot
        let mut b = start();
        let mut e = BrepEdit::new(&mut b);
        e.edit().unwrap().add_vertex(Vec3::X).unwrap();
        assert!(!e.wrote());
        assert_eq!(b.vertices().len(), 2);
    }

    #[test]
    fn snapshot_checks_face_and_deleted_definition_roots_before_edit() {
        use crate::surface::plane::Plane;
        use crate::surface::procedural_blend::corner::{CornerDefinition, EndDefinition};
        use crate::surface::surface::p2::MAX_GEOMETRY_NESTING;

        // Internal guard fixtures, not a claim that public constructors admit an
        // over-limit body. Each definition owns just one more surface.
        fn nested_definition(depth: usize) -> Surface {
            let mut surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
            for _ in 0..depth {
                let mut outer = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
                outer.set_corner_definition(CornerDefinition::End(EndDefinition {
                    support: Box::new(surface),
                    boundary: Vec::new(),
                }));
                surface = outer;
            }
            surface
        }

        for depth in [MAX_GEOMETRY_NESTING, MAX_GEOMETRY_NESTING + 1] {
            for deleted in [false, true] {
                let mut brep = Brep::new();
                brep.set_key(ObjectKey(77));
                let surface = nested_definition(depth);
                if deleted {
                    brep.deleted_surfaces.push(surface);
                } else {
                    let shell = brep.add_shell().unwrap();
                    let face = brep.add_face(shell).unwrap();
                    brep.face_mut(face).unwrap().surface = Some(surface);
                }
                let mut edited = false;
                let result = brep.with_rollback(
                    |_| {
                        edited = true;
                        Ok(())
                    },
                    |_| true,
                );
                if depth == MAX_GEOMETRY_NESTING {
                    result.unwrap();
                    assert!(edited);
                } else {
                    assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
                    assert!(!edited);
                }
                assert_eq!(brep.key(), ObjectKey(77));
                let surface = if deleted {
                    brep.deleted_surfaces.first().unwrap()
                } else {
                    brep.faces
                        .iter()
                        .next()
                        .unwrap()
                        .1
                        .surface
                        .as_ref()
                        .unwrap()
                };
                assert!(surface.procedural_definition().is_some());
            }
        }
    }

    /// A snapshot put back gives the B-rep as it was, every part an operation may change:
    /// the naming, the key, the locked box, the attributes (a temporary one too) and their
    /// lists, the notification identities of the B-rep and of its geometry, the owners
    /// and the geometry. Each part is changed by the edit first.
    #[test]
    fn a_snapshot_put_back_is_the_brep_as_it_was() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::kernel::{Kernel, KernelOptions};
        let mut k = Kernel::new(&KernelOptions::default());
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        b.set_naming(NamingScheme::Caller);
        b.set_key(ObjectKey(77));
        crate::query::brep::lock_bounding_box(&k, &mut b, false).unwrap();
        let f0 = b.face_list()[0];
        b.add_attribute(
            EntityRef::Face(f0),
            Attribute::long(10_041, 1, Behavior::Copy),
        )
        .unwrap();
        b.add_attribute(
            EntityRef::Face(f0),
            Attribute::long(10_077, 2, Behavior::Temp),
        )
        .unwrap();
        let surface_key = k
            .context
            .geometry_key(
                b.face_mut(f0)
                    .unwrap()
                    .surface
                    .as_mut()
                    .unwrap()
                    .notify_identity_slot(),
            )
            .unwrap();
        let e0 = b.edge_list()[0];
        let curve_key = k
            .context
            .geometry_key(
                b.edge_mut(e0)
                    .unwrap()
                    .curve
                    .as_mut()
                    .unwrap()
                    .notify_identity_slot(),
            )
            .unwrap();
        let progress = b.progress_tag.get();
        let surface_owner = b.face(f0).unwrap().surface.as_ref().unwrap().owner();
        assert!(surface_owner.is_some());
        let summary = |b: &Brep| {
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                b.naming(),
                b.key(),
                b.locked_bounding_box(),
                b.attributes,
                b.faces,
                b.edges
                    .iter()
                    .map(|(_, e)| format!("{e:?}"))
                    .collect::<Vec<_>>(),
                b.vertices,
                b.geometry_owner_keys,
            )
        };
        let before = summary(&b);
        let saved = b.snapshot().unwrap();
        // the edit: every part changed
        b.set_naming(NamingScheme::Notify);
        b.set_key(ObjectKey(78));
        b.set_locked_bounding_box(None);
        let temp = b.entity_attributes(EntityRef::Face(f0)).last().unwrap().0;
        assert!(b.remove_attribute(EntityRef::Face(f0), temp).unwrap());
        b.face_mut(f0).unwrap().surface = None;
        b.edge_mut(e0).unwrap().curve = None;
        let v0 = b.vertex_list()[0];
        b.vertex_mut(v0).unwrap().tolerance = 0.5;
        assert_ne!(summary(&b), before);
        b.restore(saved);
        assert_eq!(summary(&b), before);
        let surface = b.face(f0).unwrap().surface.as_ref().unwrap();
        assert_eq!(surface.notify_key(), Some(surface_key));
        assert_eq!(surface.owner(), surface_owner);
        let curve = b.edge(e0).unwrap().curve.as_ref().unwrap();
        assert_eq!(curve.notify_key(), Some(curve_key));
        assert!(Arc::ptr_eq(&b.progress_tag.get(), &progress));
        // the context still names them by the same keys
        let again = k
            .context
            .geometry_key(
                b.face_mut(f0)
                    .unwrap()
                    .surface
                    .as_mut()
                    .unwrap()
                    .notify_identity_slot(),
            )
            .unwrap();
        assert_eq!(again, surface_key);
    }

    #[test]
    fn face_topology_stamps_track_face_and_boundary_writes() {
        let mut k = crate::kernel::Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let stamps = b.face_topology_stamps();
        assert!(stamps.matches_all(&b));
        assert!(stamps.matches_boundary(&b));

        // Writing a face invalidates matches_all but preserves matches_boundary.
        let f = b.face_list()[0];
        let _ = b.face_mut(f).unwrap();
        assert!(!stamps.matches_all(&b));
        assert!(stamps.matches_boundary(&b));

        // Writing a vertex invalidates both.
        let stamps2 = b.face_topology_stamps();
        let v = b.vertex_list()[0];
        let _ = b.vertex_mut(v).unwrap();
        assert!(!stamps2.matches_all(&b));
        assert!(!stamps2.matches_boundary(&b));

        // A copy has a distinct origin and never matches.
        let copy = b.clone_standing_for_self().unwrap();
        let stamps3 = b.face_topology_stamps();
        assert!(!stamps3.matches_all(&copy));
        assert!(!stamps3.matches_boundary(&copy));
    }

    /// `remove_listed` leaves an owning list as `retain(|&x| x != id)` does, whatever the
    /// list's order (ascending, as the records were made, or an importer's) and wherever the
    /// id is (head, middle, tail, absent), and the B-rep's removals leave the lists, and
    /// their write stamps, as before.
    #[test]
    fn remove_listed_matches_retain() {
        let ascending: Vec<VertexId> = (0..40).map(VertexId::from_index).collect();
        let mut shuffled = ascending.clone();
        shuffled.reverse();
        shuffled.swap(3, 17);
        shuffled.swap(0, 39);
        let mut sparse: Vec<VertexId> = (0..40).step_by(3).map(VertexId::from_index).collect();
        sparse.rotate_left(5);
        for list in [ascending, shuffled, sparse, Vec::new()] {
            for id in (0..42).map(VertexId::from_index) {
                let mut got = list.clone();
                remove_listed(&mut got, id);
                let mut want = list.clone();
                want.retain(|&x| x != id);
                assert_eq!(got, want, "{id:?} from {list:?}");
            }
        }

        // through the B-rep: records removed from the head, middle and tail, after an
        // importer's reorder too; each removal bumps the list's write stamp
        let mut b = Brep::new();
        let vs: Vec<VertexId> = (0..12)
            .map(|i| b.add_vertex(Point3::new(f64::from(i), 0.0, 0.0)).unwrap())
            .collect();
        let mut order = vs.clone();
        order.reverse();
        b.set_vertex_list(order.clone()).unwrap();
        for &v in &[vs[0], vs[11], vs[5]] {
            let before = b.vertex_list.stamp();
            b.remove_vertex_record(v).unwrap();
            order.retain(|&x| x != v);
            assert_eq!(b.vertex_list(), order.as_slice());
            assert_ne!(b.vertex_list.stamp(), before);
        }
        let v = vs[7];
        let before = b.vertex_list.stamp();
        b.remove_from_vertex_list(v);
        order.retain(|&x| x != v);
        assert_eq!(b.vertex_list(), order.as_slice());
        assert_ne!(b.vertex_list.stamp(), before);
        // an id no longer listed: nothing removed, still one write (as `retain`)
        let before = b.vertex_list.stamp();
        b.remove_from_vertex_list(v);
        assert_eq!(b.vertex_list(), order.as_slice());
        assert_ne!(b.vertex_list.stamp(), before);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
