
    use super::*;
    use crate::geom::attribute::{AttributeStore, ObjectKey};
    use crate::geom::vector2d::Point2;
    use crate::math::Vec3;
    use crate::surface::plane::Plane;
    use crate::topology::Region;

    fn key_of(_e: EntityRef) -> ObjectRef {
        ObjectRef {
            type_code: 0,
            key: ObjectKey(0),
        }
    }

    fn on_list() -> Region {
        Region {
            in_brep: true,
            ..Region::default()
        }
    }

    #[test]
    fn unstitch_refuses_a_face_listed_twice_and_keeps_the_body() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let original = p1::faces(&b, None).unwrap();
        let face = original[0];
        let e = unstitch(&mut k, &mut b, Some(&[face, face])).unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::FaceListedTwice)
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.operation(), OP_UNSTITCH);
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(p1::faces(&b, None).unwrap(), original);
    }

    #[test]
    fn unstitch_refuses_a_skipped_face_hidden_by_another_faces_two_copies() {
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let original = p1::faces(&b, None).unwrap();
        let mut injected = false;
        let result = unstitch_with(&mut k, &mut b, None, |k, src, faces, dest| {
            let before = p1::faces(dest, None)?.len();
            let mut copies = copy_faces_carrying(k, src, faces, dest)
                .expect("normal face copy must reach the fault injection");
            if faces.len() > 1 {
                // The return trip copies the whole batch. Remove the first output
                // and make a second copy of the next source: the face count still
                // looks right, but the first source has no surviving copy.
                let (skipped, removed) = copies[0];
                let duplicated = copies[1].0;
                let editing = dest.editing_enabled();
                dest.set_editing_enabled(true);
                super::super::p5::remove_faces(k, dest, true, &[removed])
                    .expect("fault injection must remove one output");
                dest.set_editing_enabled(editing);
                copies.retain(|&(source, _)| source != skipped);
                copies.extend(
                    copy_faces_carrying(k, src, &[duplicated], dest)
                        .expect("fault injection must make a second output"),
                );
                assert_eq!(p1::faces(dest, None)?.len(), before + faces.len());
                assert_eq!(copies.len(), faces.len());
                injected = true;
            }
            Ok(copies)
        });
        assert!(injected, "did not reach the return trip: {result:?}");
        let e = result.unwrap_err();
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::FacesNotCopiedOnce)
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(p1::faces(&b, None).unwrap(), original);
        let validation = super::super::validation::check_brep(
            &mut k,
            &mut b,
            super::super::validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(validation.is_empty(), "{validation:?}");
        assert_eq!(p1::edges(&b, None).unwrap().len(), 12);
        assert_eq!(p1::vertices(&b, None).unwrap().len(), 8);
        assert!(p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .all(|e| { crate::topology::edge::faces(&b, e, None).unwrap().len() == 2 }));
    }

    #[test]
    fn unstitch_refuses_a_copy_of_the_wrong_source_and_keeps_the_body() {
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let original = p1::faces(&b, None).unwrap();
        let mut injected = false;
        let result = unstitch_with(
            &mut k,
            &mut b,
            Some(&original[..1]),
            |k, src, faces, dest| {
                let mut copies = copy_faces_carrying(k, src, faces, dest)?;
                if !injected {
                    assert_eq!(copies.len(), 1);
                    // One output arrived, but its provenance names a different source.
                    copies[0].0 = original[1];
                    injected = true;
                }
                Ok(copies)
            },
        );
        assert!(injected);
        assert_eq!(
            result
                .as_ref()
                .err()
                .map(|e| (e.operation(), e.upstream_status())),
            Some((OP_UNSTITCH, Some(crate::error::SM_ERR)))
        );
        assert_eq!(
            result.as_ref().err().and_then(SolidError::topology_failure),
            Some(&TopologyFailure::FacesNotCopiedOnce)
        );
        assert_eq!(p1::faces(&b, None).unwrap(), original);
        let validation = super::super::validation::check_brep(
            &mut k,
            &mut b,
            super::super::validation::CheckLevel::Level2,
        )
        .unwrap()
        .lines();
        assert!(validation.is_empty(), "{validation:?}");
        assert_eq!(p1::edges(&b, None).unwrap().len(), 12);
        assert_eq!(p1::vertices(&b, None).unwrap().len(), 8);
    }

    #[test]
    fn face_copy_provenance_omits_the_source_that_the_merge_skips() {
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        let mut src = create_box(&mut k, Vec3::ZERO, 20.0, 20.0, 20.0).unwrap();
        let requested = p1::faces(&src, None).unwrap();
        src.face_mut(requested[0]).unwrap().surface = None;
        let mut dest = super::super::p3::new_brep(&mut k, -1.0, -1.0).unwrap();
        let copies = copy_faces_carrying(&mut k, &mut src, &requested, &mut dest).unwrap();
        let sources: Vec<_> = copies.iter().map(|&(source, _)| source).collect();
        assert_eq!(sources, requested[1..]);
        let outputs: Vec<_> = copies.iter().map(|&(_, target)| target).collect();
        assert_eq!(outputs, p1::faces(&dest, None).unwrap());
        assert_eq!(outputs.len(), 5);
    }

    #[test]
    fn emptied_region_resets_the_infinite_region_to_the_list_head() {
        // the region is not on the list (Remove fails, ignored): the head stays, and a
        // stored head of None is the first region on the list
        let mut b = Brep::new();
        let r0 = b.add_region_record(on_list()).unwrap();
        let r1 = b.add_region_record(Region::default()).unwrap();
        assert_eq!(b.region_list_head(), None);
        remove_emptied_region(&mut b, r1).unwrap();
        assert_eq!(b.infinite_region(), Some(r0));
        assert_eq!(p1::regions(&b, None).unwrap(), vec![r0]);

        // removing the head passes it on; removing the last region empties the list
        let mut b = Brep::new();
        let r0 = b.add_region_record(on_list()).unwrap();
        let r1 = b.add_region_record(on_list()).unwrap();
        b.set_infinite_region(Some(r0));
        remove_emptied_region(&mut b, r0).unwrap();
        assert_eq!(b.infinite_region(), Some(r1));
        assert_eq!(b.region_list_head(), Some(r1));
        remove_emptied_region(&mut b, r1).unwrap();
        assert_eq!(b.infinite_region(), None);
        assert!(p1::regions(&b, None).unwrap().is_empty());

        // removing a region behind the head keeps the head
        let mut b = Brep::new();
        let r0 = b.add_region_record(on_list()).unwrap();
        let r1 = b.add_region_record(on_list()).unwrap();
        remove_emptied_region(&mut b, r1).unwrap();
        assert_eq!(b.infinite_region(), Some(r0));
        assert_eq!(p1::regions(&b, None).unwrap(), vec![r0]);
    }

    fn face_ref(f: FaceId) -> ObjectRef {
        ObjectRef {
            type_code: fp2::TYPE,
            key: ObjectKey(1 + u64::from(f.index())),
        }
    }

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z))
    }

    fn dom() -> Extent2d {
        Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0))
    }

    #[test]
    fn curve_owner_slots_retain_discarded_inputs_before_a_later_failure() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let region = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.set_infinite_region(Some(region));
        let mut owners = vec![Some(EdgeId::from_index(99))];
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let result = make_face_with_curve_owners(
            &mut k,
            &mut b,
            // All curves are discarded first; the later MakeFace region lookup
            // must fail independently of whether brep_p6 has been ported.
            Some(RegionId::from_index(12345)),
            FaceCurvesInput {
                loops: vec![3],
                curves_3d: Some(vec![None, None, None]),
                orientations: vec![OrientType::Same; 3],
                ..FaceCurvesInput::default()
            },
            plane(),
            &dom(),
            OrientType::Same,
            None,
            &face_ref,
            &mut owners,
            &mut env,
        );
        assert!(matches!(result, Err(error) if !error.is_unported()));
        assert_eq!(owners, vec![None, None, None]);
    }

    /// The unit square of the plane's parameters as four UV lines, the left one (the last)
    /// marked a vertex slot: it is made no edge, though it lifts to a unit segment on the
    /// plane, and the top ends at the loop's first vertex (a triangle of three edges);
    /// unmarked, the same loop makes four edges.
    #[test]
    fn a_vertex_slot_is_made_no_edge_whatever_it_lifts_to() {
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let build = |vertex_slots: &[usize]| {
            let mut k = Kernel::default();
            let mut b = Brep::new();
            let region = b
                .add_region_record(Region {
                    in_brep: true,
                    ..Region::default()
                })
                .unwrap();
            b.set_infinite_region(Some(region));
            let uv_curves = (0..4)
                .map(|i| {
                    let (p, q) = (corners[i], corners[(i + 1) % 4]);
                    Curve::from(
                        BSplineCurve::create_line_segment(
                            2,
                            Vec3::new(p.0, p.1, 0.0),
                            Vec3::new(q.0, q.1, 0.0),
                        )
                        .unwrap(),
                    )
                })
                .collect();
            let mut owners = Vec::new();
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut env = ed::NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &key_of,
            };
            let made = make_face_with_curve_owners_at_vertices(
                &mut k,
                &mut b,
                Some(region),
                FaceCurvesInput {
                    loops: vec![4],
                    curves_3d: None,
                    uv_curves: Some(uv_curves),
                    orientations: vec![OrientType::Same; 4],
                    loop_points: Vec::new(),
                },
                plane(),
                &dom(),
                OrientType::Same,
                None,
                &face_ref,
                vertex_slots,
                false,
                &mut owners,
                &mut env,
            )
            .unwrap();
            assert!(made.face.is_some());
            (owners, b.edges().len(), b.vertices().len())
        };
        let (owners, edges, vertices) = build(&[3]);
        assert_eq!((edges, vertices), (3, 3));
        assert!(owners[..3].iter().all(Option::is_some), "{owners:?}");
        assert_eq!(owners[3], None);
        let (owners, edges, vertices) = build(&[]);
        assert_eq!((edges, vertices), (4, 4));
        assert!(owners.iter().all(Option::is_some), "{owners:?}");
    }

    /// The unit square again, its first side on the parameters -0.03 to 0.67 and ending 3e-5
    /// short of the second: the gap is closed by moving both lines, and each edge still runs
    /// over its UV curve's parameters, so the two agree at every parameter. The first edge's
    /// line used to be left on 0 to 1, beside a trim curve on -0.03 to 0.67.
    #[test]
    fn a_line_moved_to_close_a_gap_keeps_its_parameters() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let region = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.set_infinite_region(Some(region));
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let mut uv_curves: Vec<Curve> = (0..4)
            .map(|i| {
                let (p, q) = (corners[i], corners[(i + 1) % 4]);
                let short = if i == 0 { 3e-5 } else { 0.0 };
                Curve::from(
                    BSplineCurve::create_line_segment(
                        2,
                        Vec3::new(p.0, p.1, 0.0),
                        Vec3::new(q.0 - short, q.1, 0.0),
                    )
                    .unwrap(),
                )
            })
            .collect();
        let own = Extent1d::from_min_max(-0.03, 0.67);
        assert!(uv_curves[0].reparam_bspline_to(&own).unwrap());
        let mut owners = Vec::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        make_face_with_curve_owners_at_vertices(
            &mut k,
            &mut b,
            Some(region),
            FaceCurvesInput {
                loops: vec![4],
                curves_3d: None,
                uv_curves: Some(uv_curves),
                orientations: vec![OrientType::Same; 4],
                loop_points: Vec::new(),
            },
            plane(),
            &dom(),
            OrientType::Same,
            None,
            &face_ref,
            &[],
            true,
            &mut owners,
            &mut env,
        )
        .unwrap();
        let edges = p1::edges(&b, None).unwrap();
        assert_eq!(edges.len(), 4);
        let mut on_own = 0;
        for e in edges {
            let interval = b.edge(e).unwrap().interval;
            if (interval.min() - own.min()).abs() < 1e-12 {
                assert!((interval.max() - own.max()).abs() < 1e-12, "{interval:?}");
                on_own += 1;
            }
            let edge = b.edge(e).unwrap();
            let curve = edge.curve.as_ref().unwrap();
            for eu in ed::edgeuses(&b, e, None, None).unwrap() {
                let (Some(uv), _) = eu1::uv_trim_curve(&b, eu).unwrap() else {
                    continue;
                };
                for f in [0.0, 0.25, 0.5, 1.0] {
                    let t = interval.evaluate(f);
                    let q = uv.evaluate_point(&k, t).unwrap();
                    let on = plane().evaluate_point(&k, Point2::new(q.x, q.y)).unwrap();
                    let at = curve.evaluate_point(&k, t).unwrap();
                    assert!(on.distance(at) < 2e-5, "{e:?} at {t}: {on:?} {at:?}");
                }
            }
        }
        assert_eq!(on_own, 1);
    }

    #[test]
    fn glue_no_ops() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let v0 = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let e = b.add_edge(v0, v1).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attrs,
            context: None,
            key_of: &key_of,
        };
        for (s, d) in [
            (None, Some(e)),
            (Some(e), None),
            (None, None),
            (Some(e), Some(e)),
        ] {
            glue_edges_general(
                &mut k,
                &mut b,
                s,
                OrientType::Same,
                0.0,
                true,
                d,
                None,
                &mut env,
            )
            .unwrap();
        }
        let e2 = b.add_edge(v0, v1).unwrap();
        let r = glue_edges_general(
            &mut k,
            &mut b,
            Some(e),
            OrientType::Same,
            0.0,
            true,
            Some(e2),
            None,
            &mut env,
        );
        // two bare edges (no edge uses): past the B-rep notifications the edge use walk
        // dereferences the missing primary edge use
        assert!(
            matches!(
                r,
                Err(SolidError::InvalidInput {
                    reason: "edge without primary edge use",
                    ..
                })
            ),
            "glue: {r:?}"
        );
    }

    // A triangular sheet and a separate wire: deleting the sheet's first edge is
    // non-wire, but gluing to the wire fails the real shared-endpoint check after
    // the B-rep, edge and incident-face notification prefix.
    fn glue_notification_fixture() -> (Brep, EdgeId, EdgeId, FaceId) {
        use crate::topology::shell::{ShellMembers, ShellType};
        use crate::topology::{
            Edgeuse, EdgeuseOwner, Faceuse, LoopEdge, Loopuse, LoopuseStart, Vertexuse,
            VertexuseOwner,
        };

        let mut b = Brep::new_with_infinite_region().unwrap();
        b.set_key(ObjectKey(9_876_543_210));
        let region = b.infinite_region().unwrap();
        let sheet = b.add_shell().unwrap();
        let wire = b.add_shell().unwrap();
        b.region_mut(region).unwrap().shells = vec![sheet, wire];
        for shell in [sheet, wire] {
            b.shell_mut(shell).unwrap().region = Some(region);
        }
        let face = b.add_face(sheet).unwrap();
        b.face_mut(face).unwrap().surface = Some(plane());
        b.face_mut(face).unwrap().uv_domain = dom();
        b.face_mut(face).unwrap().rectangular_trim = 0;
        let faceuses = [OrientType::Same, OrientType::Opposite].map(|orientation| {
            b.add_faceuse_record(Faceuse {
                face: Some(face),
                shell: Some(sheet),
                orientation,
                ..Faceuse::default()
            })
            .unwrap()
        });
        b.face_mut(face).unwrap().faceuse = Some(faceuses[0]);
        b.shell_mut(sheet).unwrap().shell_type = ShellType::Faceuse;
        b.shell_mut(sheet).unwrap().members = ShellMembers::Faceuses(faceuses.to_vec());
        let vertices = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, Vec3::Z + Vec3::X]
            .map(|point| b.add_vertex(point).unwrap());
        let edges = [(0, 1), (1, 2), (2, 0), (3, 4)].map(|(start, end)| {
            let edge = b.add_edge(vertices[start], vertices[end]).unwrap();
            let curve = Curve::from(crate::curve::line::Line::from_points(
                b.vertex(vertices[start]).unwrap().point,
                b.vertex(vertices[end]).unwrap().point,
                3,
            ));
            b.edge_mut(edge).unwrap().interval = curve.natural_interval();
            b.edge_mut(edge).unwrap().curve = Some(curve);
            edge
        });
        let loop_ = b
            .add_loop(
                face,
                edges[..3]
                    .iter()
                    .map(|&edge| LoopEdge {
                        edge,
                        forward: true,
                    })
                    .collect(),
            )
            .unwrap();
        let loopuses = faceuses.map(|fu| {
            b.add_loopuse_record(Loopuse {
                faceuse: Some(fu),
                loop_: Some(loop_),
                orientation: OrientType::Same,
                ..Loopuse::default()
            })
            .unwrap()
        });
        b.loop_mut(loop_).unwrap().loopuse = Some(loopuses[0]);
        for side in 0..2 {
            b.faceuse_mut(faceuses[side]).unwrap().mate = Some(faceuses[1 - side]);
            b.faceuse_mut(faceuses[side]).unwrap().loopuses = vec![loopuses[side]];
            b.loopuse_mut(loopuses[side]).unwrap().mate = Some(loopuses[1 - side]);
        }
        for (index, edge) in edges.into_iter().enumerate() {
            let ends = b.edge(edge).unwrap().vertices;
            for (side, orientation) in [OrientType::Same, OrientType::Opposite]
                .into_iter()
                .enumerate()
            {
                let vertex = ends[side];
                let vu = b
                    .add_vertexuse_record(Vertexuse {
                        vertex: Some(vertex),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                let eu = b
                    .add_edgeuse_record(Edgeuse {
                        edge: Some(edge),
                        owner: if index < 3 {
                            EdgeuseOwner::Loopuse(Some(loopuses[side]))
                        } else {
                            EdgeuseOwner::Shell(Some(wire))
                        },
                        vertexuse: Some(vu),
                        orientation,
                        ..Edgeuse::default()
                    })
                    .unwrap();
                b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(eu));
                b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
                b.edge_mut(edge).unwrap().edgeuses.push(eu);
            }
        }
        for (side, &loopuse) in loopuses.iter().enumerate() {
            let uses = edges[..3]
                .iter()
                .map(|&edge| b.edge(edge).unwrap().edgeuses[side])
                .collect::<Vec<_>>();
            b.loopuse_mut(loopuse).unwrap().start = LoopuseStart::Edgeuse(Some(uses[0]));
            for index in 0..3 {
                let (next, previous) = if side == 0 { (1, 2) } else { (2, 1) };
                let eu = b.edgeuse_mut(uses[index]).unwrap();
                eu.ccw = Some(uses[(index + next) % 3]);
                eu.cw = Some(uses[(index + previous) % 3]);
            }
        }
        b.shell_mut(wire).unwrap().shell_type = ShellType::Wire;
        b.shell_mut(wire).unwrap().members =
            ShellMembers::Edgeuse(b.edge(edges[3]).unwrap().edgeuses[0]);
        (b, edges[3], edges[0], face)
    }

    #[test]
    fn glue_destroys_transferred_edge_after_last_pair() {
        let mut k = Kernel::default();
        let (mut b, surviving, deleted, _) = glue_notification_fixture();
        let ends = b.edge(deleted).unwrap().vertices;
        let shared_ends = [ends[1], ends[0]];
        // Make the wire coincide with the sheet edge, with opposite direction.
        // Both edges share vertex identities, as GlueEdgesGeneral requires.
        let wire_uses = ed::edgeuses(&b, surviving, None, None).unwrap();
        for (eu, vertex) in wire_uses.into_iter().zip(shared_ends) {
            let vu = eu1::vertexuse(&b, eu).unwrap().unwrap();
            let old_vertex = b.vertexuse(vu).unwrap().vertex.unwrap();
            b.vertex_mut(old_vertex)
                .unwrap()
                .vertexuses
                .retain(|&candidate| candidate != vu);
            b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
            b.vertexuse_mut(vu).unwrap().vertex = Some(vertex);
        }
        b.edge_mut(surviving).unwrap().vertices = shared_ends;
        b.edge_mut(surviving).unwrap().curve =
            Some(Curve::from(crate::curve::line::Line::from_points(
                b.vertex(shared_ends[0]).unwrap().point,
                b.vertex(shared_ends[1]).unwrap().point,
                3,
            )));
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        glue_edges_general(
            &mut k,
            &mut b,
            Some(surviving),
            OrientType::Opposite,
            0.0,
            false,
            Some(deleted),
            None,
            &mut ed::NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &key_of,
            },
        )
        .unwrap();
        assert!(!p1::edges(&b, None).unwrap().contains(&deleted));
        assert!(b.edge(deleted).is_err());
        assert_eq!(b.edges().len(), 3);
        assert_eq!(ed::edgeuses(&b, surviving, None, None).unwrap().len(), 2);
    }

    #[test]
    fn glue_destruction_notifies_and_clears_the_deleted_edges_attribute_users() {
        // `delete pDeleteEdge`: ~SmEdge notifies SM_NO_DESTRUCTION with DoingBoolean set,
        // ~SmAObject removes the edge from its attributes (issue #556).
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::topology::edge::notification_test_support as callbacks;
        let mut k = Kernel::default();
        let events = callbacks::install(&mut k.context);
        let (mut b, surviving, deleted, _) = glue_notification_fixture();
        let ends = b.edge(deleted).unwrap().vertices;
        let shared_ends = [ends[1], ends[0]];
        let wire_uses = ed::edgeuses(&b, surviving, None, None).unwrap();
        for (eu, vertex) in wire_uses.into_iter().zip(shared_ends) {
            let vu = eu1::vertexuse(&b, eu).unwrap().unwrap();
            let old_vertex = b.vertexuse(vu).unwrap().vertex.unwrap();
            b.vertex_mut(old_vertex)
                .unwrap()
                .vertexuses
                .retain(|&candidate| candidate != vu);
            b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
            b.vertexuse_mut(vu).unwrap().vertex = Some(vertex);
        }
        b.edge_mut(surviving).unwrap().vertices = shared_ends;
        b.edge_mut(surviving).unwrap().curve =
            Some(Curve::from(crate::curve::line::Line::from_points(
                b.vertex(shared_ends[0]).unwrap().point,
                b.vertex(shared_ends[1]).unwrap().point,
                3,
            )));
        // distinct identities per entity (the module's `key_of` names every edge alike)
        let key_of = crate::topology::loopuse::notify_ref;
        let surviving_ref = key_of(EntityRef::Edge(surviving));
        let deleted_ref = key_of(EntityRef::Edge(deleted));
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let shared = attributes
            .insert(Attribute::long(81, 912, Behavior::Reference))
            .unwrap();
        attributes.add_attribute(surviving_ref.key, shared).unwrap();
        attributes.add_attribute(deleted_ref.key, shared).unwrap();
        glue_edges_general(
            &mut k,
            &mut b,
            Some(surviving),
            OrientType::Opposite,
            0.0,
            false,
            Some(deleted),
            None,
            &mut ed::NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &key_of,
            },
        )
        .unwrap();
        assert!(b.edge(deleted).is_err());
        assert_eq!(attributes.users(shared).unwrap(), vec![surviving_ref.key]);
        assert!(!k.context.doing_boolean());
        // one SM_NO_DESTRUCTION of the deleted edge for each installed callback
        let mut destructions: Vec<_> = events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.operation == NotifyOperation::Destruction)
            .map(|e| (e.callback, e.caller))
            .collect();
        destructions.sort_by_key(|(callback, _)| *callback);
        assert_eq!(
            destructions,
            vec![("system", deleted_ref), ("user", deleted_ref)]
        );
    }

    #[test]
    fn glue_face_pre_edit_preserves_caller_notifications_on_error() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::geom::context::Context;
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::topology::Topology;

        for with_context in [true, false] {
            let mut k = Kernel::default();
            let kernel_events = callbacks::install(&mut k.context);
            let mut context = Context::default();
            let events = callbacks::install(&mut context);
            let (mut b, surviving, deleted, face) = glue_notification_fixture();
            assert!(ed::is_wire(&b, surviving).unwrap());
            assert!(!ed::is_wire(&b, deleted).unwrap());
            assert_eq!(ed::faces(&b, deleted, None).unwrap(), vec![face]);
            let key_of = |entity| {
                let mut object = crate::topology::loopuse::notify_ref(entity);
                object.key.0 += 400_000;
                object
            };
            let brep = p2::brep_ref(&b);
            let surviving_ref = key_of(EntityRef::Edge(surviving));
            let deleted_ref = key_of(EntityRef::Edge(deleted));
            let face_ref = key_of(EntityRef::Face(face));
            let mut edge_record = Topology::default();
            edge_record.set_user_index1(73);
            edge_record.set_all_flags(0x40);
            let mut face_record = Topology::default();
            face_record.set_user_index1(912);
            let mut records =
                crate::topology::topology::NotifyRecords::from(std::collections::BTreeMap::from([
                    (surviving_ref.key, edge_record),
                    (deleted_ref.key, edge_record),
                    (face_ref.key, face_record),
                ]));
            let before = records.clone();
            let mut attributes = AttributeStore::default();
            let label = attributes
                .insert(Attribute::long(81, 912, Behavior::Reference))
                .unwrap();
            attributes.add_attribute(face_ref.key, label).unwrap();
            let result = glue_edges_general(
                &mut k,
                &mut b,
                Some(surviving),
                OrientType::Opposite,
                0.0,
                false,
                Some(deleted),
                None,
                &mut ed::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: if with_context {
                        Some(&mut context)
                    } else {
                        None
                    },
                    key_of: &key_of,
                },
            );
            assert_eq!(
                result
                    .as_ref()
                    .err()
                    .map(|e| (e.operation(), e.upstream_status())),
                Some((OP, Some(crate::error::SM_ERR)))
            );
            assert_eq!(b.face(face).unwrap().rectangular_trim, fp2::UNSURE);
            assert_eq!((b.edges().len(), b.vertices().len()), (4, 5));
            assert_eq!(records, before);
            assert_eq!(attributes.find_attribute(face_ref.key, 81), Some(label));
            callbacks::assert_installed(&context, &events);
            callbacks::assert_installed(&k.context, &kernel_events);
            assert!(kernel_events.lock().unwrap().is_empty());
            let expected = if with_context {
                [
                    (NotifyOperation::PreEdit, brep, [Some(brep), None, None]),
                    (
                        NotifyOperation::PreEdit,
                        surviving_ref,
                        [Some(surviving_ref), Some(brep), None],
                    ),
                    (
                        NotifyOperation::MergeInBrep,
                        brep,
                        [Some(surviving_ref), Some(deleted_ref), Some(brep)],
                    ),
                    (
                        NotifyOperation::PreEdit,
                        face_ref,
                        [Some(face_ref), Some(brep), None],
                    ),
                ]
                .into_iter()
                .flat_map(|(operation, caller, data)| {
                    ["user", "system"].map(|callback| callbacks::Event {
                        callback,
                        operation,
                        caller,
                        data,
                    })
                })
                .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            assert_eq!(*events.lock().unwrap(), expected);
        }
    }

    #[test]
    fn make_face_needs_a_surface() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let opts = MakeFaceOptions::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attrs,
            context: None,
            key_of: &key_of,
        };
        let e = make_face(
            &mut k,
            &mut b,
            None,
            &[],
            &[],
            &[],
            None,
            &dom(),
            OrientType::Same,
            &opts,
            &face_ref,
            &mut env,
        );
        assert_eq!(
            e.as_ref().err().and_then(SolidError::upstream_status),
            Some(SM_ERR_NULL_POINTER)
        );
        assert_eq!(
            e.as_ref().err().and_then(SolidError::topology_failure),
            Some(&TopologyFailure::NoSurfaceGiven)
        );
        let e = make_face(
            &mut k,
            &mut b,
            None,
            &[],
            &[],
            &[],
            Some(plane()),
            &dom(),
            OrientType::Same,
            &opts,
            &face_ref,
            &mut env,
        );
        // no infinite region: MakeFaceTopology's NULL region
        assert_eq!(
            e.as_ref().err().and_then(SolidError::upstream_status),
            Some(SM_ERR_NULL_POINTER)
        );
        assert_eq!(
            e.as_ref().err().and_then(SolidError::topology_failure),
            Some(&TopologyFailure::NoInfiniteRegion)
        );
        let inf = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        b.set_infinite_region_record(Some(inf));
        let e = make_face(
            &mut k,
            &mut b,
            None,
            &[],
            &[],
            &[],
            Some(plane()),
            &dom(),
            OrientType::Same,
            &opts,
            &face_ref,
            &mut env,
        );
        // the infinite region: an edgeless face in a new shell of that region
        let made = e.unwrap();
        let face = made.face.unwrap();
        let shell = made.shell.unwrap();
        assert_eq!(made.region, None);
        assert_eq!(b.region(inf).unwrap().shells, vec![shell]);
        assert_eq!(b.face(face).unwrap().uv_domain, dom());
        assert_eq!(
            b.face(face).unwrap().surface.as_ref().unwrap().owner(),
            Some(face_ref(face))
        );
    }

    #[test]
    fn transfer_installs_original_surface_identity_in_actual_face() {
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let mut surface = plane();
        let key = k
            .context
            .geometry_key(surface.notify_identity_slot())
            .unwrap();
        let mut transfer = p6::FaceSurfaceTransfer::new(surface);
        let mut out = NewFace::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        make_face_with_curves_transfer(
            &mut k,
            &mut b,
            None,
            FaceCurvesInput {
                loops: vec![1],
                curves_3d: Some(vec![None]),
                orientations: vec![OrientType::Same],
                ..Default::default()
            },
            &mut transfer,
            &dom(),
            OrientType::Same,
            None,
            &face_ref,
            &mut env,
            &mut out,
        )
        .unwrap();
        let face = out.face.unwrap();
        assert_eq!(transfer.installed_face(), Some(face));
        assert!(
            matches!(transfer.into_location().unwrap(), p6::FaceSurfaceLocation::Installed(id) if id==face)
        );
        let installed = b.face(face).unwrap().surface.as_ref().unwrap();
        // Clone resets the issued identity: this proves transfer of the original,
        // rather than merely equal geometry or a copied owner field.
        assert_eq!(installed.notify_key(), Some(key));
        assert_eq!(installed.owner(), Some(face_ref(face)));
        assert_eq!(
            b.geometry_owner_keys.get(&EntityRef::Face(face)),
            Some(&face_ref(face))
        );
        assert_eq!(
            installed.owner_zone_tol_3d(),
            Some(b.face(face).unwrap().tolerance)
        );
    }

    #[test]
    fn transfer_failure_keeps_surface_owner_consistent_with_its_location() {
        // Invalid arena ids are Rust-only failure injection, never C++ inputs.
        for late in [false, true] {
            for old_owner in [None, Some(face_ref(FaceId::from_index(99)))] {
                let mut k = Kernel::default();
                let mut b = if late {
                    Brep::new_with_infinite_region().unwrap()
                } else {
                    Brep::new()
                };
                let mut surface = plane();
                surface.set_owner(old_owner);
                let key = k
                    .context
                    .geometry_key(surface.notify_identity_slot())
                    .unwrap();
                let mut transfer = p6::FaceSurfaceTransfer::new(surface);
                let mut out = MakeFaceAttempt {
                    status: Ok(()),
                    region: None,
                    shell: None,
                    face: None,
                };
                let mut records = crate::topology::topology::NotifyRecords::new();
                let mut attributes = AttributeStore::default();
                let mut env = ed::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: None,
                    key_of: &key_of,
                };
                let vertices = [VertexId::from_index(99)];
                let result = make_face_transfer_attempt_with_state(
                    &mut k,
                    &mut b,
                    None,
                    &[],
                    &[],
                    if late { &vertices } else { &[] },
                    &mut transfer,
                    &dom(),
                    OrientType::Same,
                    &MakeFaceOptions::default(),
                    &face_ref,
                    &mut ed::NotifyState::from_env(&mut env),
                    false,
                    &mut out,
                );
                assert_eq!(out.region, None);
                if late {
                    assert!(matches!(result, Err(SolidError::NotFound { .. })));
                    assert!(out.status.is_ok());
                    let face = out.face.unwrap();
                    assert!(out.shell.is_some());
                    assert_eq!(transfer.installed_face(), Some(face));
                    assert!(
                        matches!(transfer.into_location().unwrap(), p6::FaceSurfaceLocation::Installed(id) if id == face)
                    );
                    let record = b.face(face).unwrap();
                    let installed = record.surface.as_ref().unwrap();
                    assert!(matches!(
                        installed.kind(),
                        crate::surface::surface::SurfaceKind::Plane(_)
                    ));
                    assert_eq!(installed.notify_key(), Some(key));
                    assert_eq!(installed.owner(), Some(face_ref(face)));
                    assert_eq!(
                        b.geometry_owner_keys.get(&EntityRef::Face(face)),
                        Some(&face_ref(face))
                    );
                    assert_eq!(installed.owner_zone_tol_3d(), Some(record.tolerance));
                } else {
                    result.unwrap();
                    assert_eq!(
                        out.status
                            .as_ref()
                            .err()
                            .and_then(SolidError::upstream_status),
                        Some(SM_ERR_NULL_POINTER)
                    );
                    assert_eq!(out.face, None);
                    assert_eq!(out.shell, None);
                    assert!(b.faces().is_empty());
                    assert!(b.geometry_owner_keys.is_empty());
                    match transfer.into_location().unwrap() {
                        p6::FaceSurfaceLocation::Owned(surface) => {
                            assert_eq!(surface.notify_key(), Some(key));
                            assert_eq!(surface.owner(), old_owner);
                        }
                        p6::FaceSurfaceLocation::Installed(_) => {
                            panic!("surface installed before early failure")
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn failed_transfer_retains_original_surface_and_partial_wire_topology() {
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let mut surface = plane();
        let key = k
            .context
            .geometry_key(surface.notify_identity_slot())
            .unwrap();
        let mut transfer = p6::FaceSurfaceTransfer::new(surface);
        let mut out = NewFace::default();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let error = make_face_with_curves_transfer(
            &mut k,
            &mut b,
            None,
            FaceCurvesInput {
                loops: vec![1],
                curves_3d: Some(vec![Some(Curve::from(
                    crate::curve::line::Line::from_points(Point3::ZERO, Point3::X, 3),
                ))]),
                orientations: vec![OrientType::Same],
                ..Default::default()
            },
            &mut transfer,
            &dom(),
            OrientType::Same,
            None,
            &face_ref,
            &mut env,
            &mut out,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            SolidError::InvalidInput {
                reason: "loop does not close",
                ..
            }
        ));
        assert_eq!(out.face, None);
        assert_eq!(transfer.installed_face(), None);
        match transfer.into_location().unwrap() {
            p6::FaceSurfaceLocation::Owned(surface) => {
                assert_eq!(surface.notify_key(), Some(key));
                assert_eq!(surface.owner(), None);
            }
            p6::FaceSurfaceLocation::Installed(_) => {
                panic!("surface installed before failed loop construction")
            }
        }
        assert_eq!(b.vertices().len(), 1);
        assert_eq!(b.shells().len(), 1);
        assert_eq!(b.vertexuses().len(), 1);
        assert!(b.faces().is_empty());
        let (vertex, _) = b.vertices().iter().next().unwrap();
        assert!(records.contains_key(&key_of(EntityRef::Vertex(vertex)).key));
    }

    #[test]
    fn face_with_curves_forwards_owner_keys_in_both_context_modes() {
        use crate::geom::context::Context;
        use crate::topology::edge::notification_test_support as callbacks;
        use std::cell::Cell;

        for kernel_context in [false, true] {
            let mut k = Kernel::default();
            let kernel_events = callbacks::install(&mut k.context);
            let mut external = Context::default();
            let external_events = callbacks::install(&mut external);
            let mut b = Brep::new();
            let region = b
                .add_region_record(Region {
                    in_brep: true,
                    ..Region::default()
                })
                .unwrap();
            let shell = b.add_shell().unwrap();
            b.add_face(shell).unwrap();
            let expected_id = FaceId::from_index(1);
            let owner = ObjectRef {
                type_code: fp2::TYPE,
                key: ObjectKey(9001),
            };
            let requested = Cell::new(None);
            let this_face = |face| {
                requested.set(Some(face));
                owner
            };
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let input = FaceCurvesInput {
                loops: vec![1],
                curves_3d: Some(vec![None]),
                orientations: vec![OrientType::Same],
                ..Default::default()
            };
            let key = |entity| match entity {
                EntityRef::Face(face) => {
                    assert_eq!(face, expected_id);
                    owner
                }
                _ => key_of(entity),
            };
            let result = if kernel_context {
                make_face_with_curves_with_kernel_context(
                    &mut k,
                    &mut b,
                    Some(region),
                    input,
                    plane(),
                    &dom(),
                    OrientType::Same,
                    None,
                    &this_face,
                    &mut ed::NotificationStores {
                        records: &mut records,
                        attributes: &mut attributes,
                        key_of: &key,
                    },
                )
            } else {
                make_face_with_curves(
                    &mut k,
                    &mut b,
                    Some(region),
                    input,
                    plane(),
                    &dom(),
                    OrientType::Same,
                    None,
                    &this_face,
                    &mut ed::NotifyEnv {
                        records: &mut records,
                        attributes: &mut attributes,
                        context: Some(&mut external),
                        key_of: &key,
                    },
                )
            };
            let made = result.unwrap();
            assert_eq!(made.face, Some(expected_id));
            assert_eq!(requested.get(), Some(expected_id));
            assert_eq!(
                b.face(expected_id)
                    .unwrap()
                    .surface
                    .as_ref()
                    .unwrap()
                    .owner(),
                Some(owner)
            );
            assert!(records.contains_key(&owner.key));
            let kernel_guard = kernel_events.lock().unwrap();
            let external_guard = external_events.lock().unwrap();
            let (selected, other) = if kernel_context {
                (&*kernel_guard, &*external_guard)
            } else {
                (&*external_guard, &*kernel_guard)
            };
            assert!(!selected.is_empty());
            assert!(other.is_empty());
            drop(kernel_guard);
            drop(external_guard);
            callbacks::assert_installed(&k.context, &kernel_events);
            callbacks::assert_installed(&external, &external_events);
        }
    }

    #[test]
    fn kernel_face_constructor_validates_before_and_after_shell_vertex_construction() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let region = b.add_region_record(Region::default()).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key_of = crate::topology::loopuse::notify_ref;
        let mut stores = ed::NotificationStores {
            records: &mut records,
            attributes: &mut attributes,
            key_of: &key_of,
        };
        let mut run = |input| {
            make_face_with_curves_with_kernel_context(
                &mut k,
                &mut b,
                Some(region),
                input,
                plane(),
                &dom(),
                OrientType::Same,
                None,
                &|_| panic!("no face before shell vertex construction"),
                &mut stores,
            )
        };
        assert!(matches!(
            run(FaceCurvesInput {
                loops: vec![1],
                ..Default::default()
            }),
            Err(SolidError::InvalidInput {
                reason: "no curves",
                ..
            })
        ));
        let input = FaceCurvesInput {
            loops: vec![1],
            curves_3d: Some(vec![Some(Curve::from(
                crate::curve::line::Line::from_points(Point3::ZERO, Point3::new(1.0, 0.0, 0.0), 3),
            ))]),
            orientations: vec![OrientType::Same],
            ..Default::default()
        };
        assert!(matches!(
            run(input),
            Err(SolidError::InvalidInput {
                reason: "loop does not close",
                ..
            })
        ));
        assert_eq!(b.vertices().len(), 1);
        assert_eq!(b.shells().len(), 1);
        assert_eq!(b.vertexuses().len(), 1);
        assert!(b.edges().is_empty());
        assert!(b.faces().is_empty());
        assert_eq!(records.len(), 3);
        let (vertex, v) = b.vertices().iter().next().unwrap();
        let (shell, s) = b.shells().iter().next().unwrap();
        assert_eq!(v.point, Point3::ZERO);
        assert_eq!(s.region, Some(region));
        assert_eq!(b.region(region).unwrap().shells, vec![shell]);
        for entity in [
            EntityRef::Vertex(vertex),
            EntityRef::Shell(shell),
            EntityRef::Vertexuse(v.vertexuses[0]),
        ] {
            assert!(records.contains_key(&key_of(entity).key));
        }
    }

    #[test]
    fn face_with_curves_input_errors() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let r = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attrs,
            context: None,
            key_of: &key_of,
        };
        let mut run = |b: &mut Brep, input: FaceCurvesInput, region| {
            make_face_with_curves(
                &mut k,
                b,
                region,
                input,
                plane(),
                &dom(),
                OrientType::Same,
                None,
                &face_ref,
                &mut env,
            )
        };
        // no curves
        let e = run(
            &mut b,
            FaceCurvesInput {
                loops: vec![1],
                ..Default::default()
            },
            Some(r),
        );
        assert!(matches!(e, Err(SolidError::InvalidInput { .. })));
        // no loops
        let input = FaceCurvesInput {
            curves_3d: Some(Vec::new()),
            ..Default::default()
        };
        assert!(matches!(
            run(&mut b, input, Some(r)),
            Err(SolidError::InvalidInput { .. })
        ));
        // a NULL region is the infinite region: a degenerate curve only leaves no
        // edges, so MakeFace makes an edgeless face
        b.set_infinite_region_record(Some(r));
        let input = FaceCurvesInput {
            loops: vec![1],
            curves_3d: Some(vec![None]),
            orientations: vec![OrientType::Same],
            ..Default::default()
        };
        let first = run(&mut b, input.clone(), None).unwrap();
        let second = run(&mut b, input, Some(r)).unwrap();
        assert_eq!(first.face, Some(FaceId::from_index(0)));
        assert_eq!(second.face, Some(FaceId::from_index(1)));
        // more loop entries than curves
        let input = FaceCurvesInput {
            loops: vec![3],
            curves_3d: Some(vec![None]),
            orientations: vec![OrientType::Same],
            ..Default::default()
        };
        assert!(matches!(
            run(&mut b, input, Some(r)),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn merge_self_without_curves() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let s = b.add_shell().unwrap();
        let f = b.add_face(s).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attrs,
            context: None,
            key_of: &key_of,
        };
        let curve_ref = |_: EdgeId, type_code: i64| ObjectRef {
            type_code,
            key: ObjectKey(0),
        };
        assert!(merge_self_intersection_curves(
            &mut k,
            &mut b,
            Some(f),
            1e-5,
            &[],
            &mut env,
            &curve_ref
        )
        .unwrap()
        .is_empty());
        assert!(merge_self_intersection_curves(
            &mut k,
            &mut b,
            None,
            1e-5,
            &[],
            &mut env,
            &curve_ref
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn read_errors_and_deferral() {
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let mut store = AttributeStore::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut env = TopologyEnv {
            all_attributes: &[],
            attributes: &mut store,
            // distinct, typed identities (`TopologyEnv::key_of`; the module's `key_of`
            // names every object alike)
            key_of: &crate::topology::loopuse::notify_ref,
            records: &mut records,
            next_key: 1,
        };
        // an empty file is refused: it has no shell count, and upstream goes on with
        // its uninitialised lCount (#2058)
        let r = read_from_file(&mut k, &mut b, Vec::new(), FileType::Ascii, false, &mut env);
        assert!(
            matches!(r, Err(SolidError::InvalidInput { .. })),
            "read: {r:?}"
        );
        // the file of an empty B-rep reads as one, whose (absent) UV trim curves
        // sm_CheckAndFixUVTrimCurves finds nothing to fix in
        let empty = crate::topology::brep_data::EMPTY_ASCII_BODY
            .as_bytes()
            .to_vec();
        let r = read_from_file(&mut k, &mut b, empty, FileType::Ascii, false, &mut env);
        assert!(r.is_ok(), "read: {r:?}");
        let mut src = Brep::new();
        let mut dest = Brep::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attrs,
            context: None,
            key_of: &key_of,
        };
        // no faces to copy: past SetTolerance (topology.brep_p2) and the infinite region
        // (topology.brep_p1, #246) nothing runs
        let r = copy_faces(&mut k, &mut src, &[], &mut dest, false, &face_ref, &mut env);
        assert!(
            matches!(&r, Ok((faces, true)) if faces.is_empty()),
            "copy: {r:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
