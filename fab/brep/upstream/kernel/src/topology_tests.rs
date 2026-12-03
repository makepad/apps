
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
    fn a_trial_copy_keeping_definitions_keeps_every_face_s_definition() {
        use crate::kernel::Kernel;
        use crate::primitive::api_curves::create_line_segment;
        use crate::sweep::screw::screw_sweep;

        let mut k = Kernel::default();
        let points = [
            Vec3::new(4.1, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.9),
            Vec3::new(4.1, 0.0, 0.9),
        ];
        let profile: Vec<Curve> = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&a, &b)| Curve::from(create_line_segment(a, b).unwrap()))
            .collect();
        let b = screw_sweep(&mut k, &profile, Vec3::ZERO, Vec3::Z, 1.5, 2.0, 1.5e-4).unwrap();
        let defined = |b: &Brep| -> Vec<FaceId> {
            b.faces()
                .iter()
                .filter(|(_, f)| {
                    f.surface
                        .as_ref()
                        .is_some_and(|s| s.procedural_definition().is_some())
                })
                .map(|(id, _)| id)
                .collect()
        };
        let kept = defined(&b);
        assert!(!kept.is_empty(), "the thread keeps no definition");
        assert_eq!(
            defined(&b.clone_for_trial_keeping_definitions().unwrap()),
            kept
        );
        // the copy without them drops them: the check above tells the two apart
        assert!(defined(&b.clone_for_trial().unwrap()).is_empty());
    }

    #[test]
    fn rollback_preserves_iso_edge_sweep_definition() {
        use crate::curve::curve::CurveKind;
        use crate::curve::iso_curve::IsoCurve;
        use crate::kernel::Kernel;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::primitive::api_curves::create_line_segment;
        use crate::sweep::screw::screw_sweep;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel::default();
        let points = [
            Vec3::new(4.1, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.9),
            Vec3::new(4.1, 0.0, 0.9),
        ];
        let profile: Vec<Curve> = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&a, &b)| Curve::from(create_line_segment(a, b).unwrap()))
            .collect();
        let mut b = screw_sweep(&mut k, &profile, Vec3::ZERO, Vec3::Z, 1.5, 2.0, 1.5e-4).unwrap();
        assert!(brep::p2::is_manifold_solid(&b).unwrap());

        // Only replace an actual wall boundary with the same parameterization, not
        // just a curve with the same endpoints. The body's own tolerance is the gate.
        let mut replacement = None;
        'faces: for (face_id, face) in b.faces().iter() {
            let Some(wall) = face.surface.as_ref() else {
                continue;
            };
            if wall.procedural_sweep().is_none() {
                continue;
            }
            wall.check_evaluation_copy_depth(1).unwrap();
            let domain = wall.natural_uv_domain_if_built();
            for (direction, parameter) in [
                (SurfParamType::U, domain.u_interval().min()),
                (SurfParamType::U, domain.u_interval().max()),
                (SurfParamType::V, domain.v_interval().min()),
                (SurfParamType::V, domain.v_interval().max()),
            ] {
                let iso = IsoCurve::from_surface(
                    &k,
                    wall.clone_exact_bounded(),
                    direction,
                    parameter,
                    false,
                    false,
                )
                .unwrap();
                let candidate = Curve::from(iso);
                let natural = candidate.natural_interval();
                for loop_id in &face.loops {
                    for use_ in &b.loop_(*loop_id).unwrap().edges {
                        let edge = b.edge(use_.edge).unwrap();
                        let Some(old) = edge.curve.as_ref() else {
                            continue;
                        };
                        let interval = edge.interval;
                        if interval.min() < natural.min() || interval.max() > natural.max() {
                            continue;
                        }
                        let tolerance = b.tolerance().max(edge.tolerance);
                        let matches = [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().all(|fraction| {
                            let t = interval.min() + fraction * (interval.max() - interval.min());
                            match (old.evaluate_point(&k, t), candidate.evaluate_point(&k, t)) {
                                (Ok(a), Ok(c)) => (a - c).length() <= tolerance,
                                _ => false,
                            }
                        });
                        if matches {
                            let mut candidate = candidate;
                            candidate.set_owner(old.owner(), None);
                            replacement = Some((face_id, use_.edge, candidate));
                            break 'faces;
                        }
                    }
                }
            }
        }
        let (_face, edge, curve) = replacement.expect("no matching parameterized wall boundary");
        b.edge_mut(edge).unwrap().curve = Some(curve);
        let check = check_brep(&mut k, &mut b, CheckLevel::Level1).unwrap();
        assert!(check.is_valid(), "invalid fixture: {:?}", check.lines());
        let key = k
            .context
            .geometry_key(
                b.edge_mut(edge)
                    .unwrap()
                    .curve
                    .as_mut()
                    .unwrap()
                    .notify_identity_slot(),
            )
            .unwrap();

        // No geometry evaluation while reading the state: include the whole sweep
        // definition, its explicit certificate and stations, and both owners.
        let state = |body: &Brep| {
            let e = body.edge(edge).unwrap();
            let c = e.curve.as_ref().unwrap();
            let CurveKind::Iso(iso) = c.kind() else {
                panic!("edge is not iso")
            };
            let surface = iso.surface();
            assert!(matches!(
                surface.kind(),
                crate::surface::surface::SurfaceKind::BSpline(_)
            ));
            let definition = surface.procedural_definition().expect("lost definition");
            let sweep = surface.procedural_sweep().expect("lost sweep");
            (
                e.interval,
                e.tolerance,
                c.owner(),
                c.notify_key(),
                iso.surf_param(),
                iso.iso_parameter(),
                iso.from_left(),
                surface.owner(),
                surface.natural_uv_domain_if_built(),
                (
                    format!("{:?}", sweep.definition()),
                    sweep.definition().stations().to_vec(),
                    sweep.bound(),
                    definition.bound(),
                ),
            )
        };
        let before = state(&b);
        assert_eq!(before.3, Some(key));
        eprintln!("fixture Level1 valid; edge {edge:?}, notification key {key:?}, stations {:?}, bound {:?}", before.9.1, before.9.2);
        let old_tolerance = b.edge(edge).unwrap().tolerance;
        b.with_rollback(
            |body| {
                body.edge_mut(edge)?.tolerance = old_tolerance + 1.0;
                Ok(())
            },
            Result::is_ok,
        )
        .unwrap();
        assert_eq!(b.edge(edge).unwrap().tolerance, old_tolerance + 1.0);
        b.edge_mut(edge).unwrap().tolerance = old_tolerance;
        assert_eq!(state(&b), before);
        eprintln!("successful edit control passed");
        let mut ran = false;
        let result: Result<()> = b.with_rollback(
            |body| {
                ran = true;
                body.edge_mut(edge)?.curve = None;
                Err(SolidError::InvalidInput {
                    operation: "rollback_test",
                    reason: "intended refusal",
                })
            },
            Result::is_ok,
        );
        assert!(ran);
        assert!(matches!(
            result,
            Err(SolidError::InvalidInput {
                operation: "rollback_test",
                reason: "intended refusal"
            })
        ));
        eprintln!(
            "failed edit ran, mutated edge, returned intended refusal; restored key {:?}",
            b.edge(edge).unwrap().curve.as_ref().unwrap().notify_key()
        );
        assert_eq!(state(&b), before);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
