
    use super::*;

    fn square(k: &Kernel) -> (PolyBrep, PolyFaceId, PolyLoopId, Vec<PolyEdgeId>) {
        let mut b = PolyBrep::new(k, 1.0e-5);
        let r = b.add_region().unwrap();
        let s = b.add_shell(r).unwrap();
        let f = b.add_face(k, s, 1.0e-5, None).unwrap();
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let vs: Vec<_> = pts
            .iter()
            .map(|&p| b.add_vertex(k, p, 1.0e-5).unwrap())
            .collect();
        let l = b.start_poly_edge_loop(f).unwrap();
        let mut es = Vec::new();
        for j in 0..4 {
            es.push(
                b.add_poly_edge(k, l, 1.0e-5, pts[j], pts[(j + 1) % 4], vs[j])
                    .unwrap(),
            );
        }
        b.finish_poly_edge_loop(l).unwrap();
        (b, f, l, es)
    }

    /// The caller's poly B-rep and arguments, named at their sites with upstream's status.
    #[test]
    fn the_callers_poly_brep_is_named_at_its_sites() {
        use crate::error::query::QueryFailure as F;
        use crate::error::{ErrorKind, SM_ERR, SM_ERR_NULL_POINTER};
        let named = |e: SolidError, cause: F, status: i32| {
            assert_eq!(e.query_failure(), Some(&cause), "{e}");
            assert_eq!(e.sm_status(), Some(status), "{e}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
        };
        let k = Kernel::default();
        let (mut b, f, _, es) = square(&k);
        // a loop finished without an edge
        let empty = b.start_poly_edge_loop(f).unwrap();
        named(
            b.finish_poly_edge_loop(empty).unwrap_err(),
            F::PolyLoopEmpty,
            SM_ERR,
        );
        // an edge that does not start where the loop's last edge ends
        let open = b.start_poly_edge_loop(f).unwrap();
        let (p, q, far) = (
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(5.0, 5.0, 0.0),
        );
        let v = b.add_vertex(&k, p, 1.0e-5).unwrap();
        let w = b.add_vertex(&k, far, 1.0e-5).unwrap();
        b.add_poly_edge(&k, open, 1.0e-5, p, q, v).unwrap();
        let e = b.add_poly_edge(&k, open, 1.0e-5, far, p, w).unwrap_err();
        named(e, F::PolyEdgeNotContinuing, SM_ERR);
        // a loop finished while its last edge ends away from its first vertex
        let short = b.start_poly_edge_loop(f).unwrap();
        b.add_poly_edge(&k, short, 1.0e-5, p, q, v).unwrap();
        named(
            b.finish_poly_edge_loop(short).unwrap_err(),
            F::PolyLoopNotClosed,
            SM_ERR,
        );
        // an edge taken off a vertex it does not start at, then off its own
        let start = b.edge_start_poly_vertex(es[0]).unwrap().unwrap();
        let other = b.edge_start_poly_vertex(es[1]).unwrap().unwrap();
        let e = b.vertex_remove_poly_edge(other, es[0]).unwrap_err();
        named(e, F::PolyEdgeNotAtVertex, SM_ERR);
        b.vertex_remove_poly_edge(start, es[0]).unwrap();
        let e = b.edge_bounding_box(es[0]).unwrap_err();
        named(e, F::PolyEdgeWithoutVertex, SM_ERR_NULL_POINTER);
        // an edge linked into a second ring leaves its first ring's other edge outside it
        b.link_radials(&[es[0], es[1]]).unwrap();
        b.link_radials(&[es[0], es[2]]).unwrap();
        named(
            b.edge_all_radials(es[1]).unwrap_err(),
            F::PolyRadialRingNotClosed,
            SM_ERR,
        );
    }

    #[test]
    fn destroy_clears_original_back_pointers() {
        let k = Kernel::default();
        let build = |ok: bool| {
            let (mut poly, ..) = square(&k);
            let pv = poly.poly_vertices();
            let mut b = Brep::new();
            let ov: Vec<VertexId> = (0..3)
                .map(|_| {
                    b.add_vertex_record(crate::topology::Vertex::default())
                        .unwrap()
                })
                .collect();
            // ov[0] names pv[0]; ov[1] names another poly vertex; ov[2] names none.
            vertex::set_poly_vertex(&mut b, ov[0], Some(pv[0])).unwrap();
            vertex::set_poly_vertex(&mut b, ov[1], Some(pv[3])).unwrap();
            for (j, &v) in pv.iter().take(3).enumerate() {
                poly.vertex_set_original_vertex(v, Some(ObjectKey(j as u64 + 1)))
                    .unwrap();
            }
            poly.set_ok_back_ptrs(ok);
            (poly, b, ov, pv)
        };
        let resolve = |ov: Vec<VertexId>| {
            move |key: ObjectKey| {
                ov.get(usize::try_from(key.0).ok()?.checked_sub(1)?)
                    .copied()
            }
        };

        let (poly, mut b, ov, pv) = build(true);
        let r = resolve(ov.clone());
        let r: &dyn Fn(ObjectKey) -> Option<VertexId> = &r;
        poly.destroy_with_original(Some((&mut b, r))).unwrap();
        assert_eq!(vertex::poly_vertex(&b, ov[0]).unwrap(), None);
        assert_eq!(vertex::poly_vertex(&b, ov[1]).unwrap(), Some(pv[3]));
        assert_eq!(vertex::poly_vertex(&b, ov[2]).unwrap(), None);

        // Without valid back pointers nothing is followed.
        let (poly, b, ov, pv) = build(false);
        poly.destroy().unwrap();
        assert_eq!(vertex::poly_vertex(&b, ov[0]).unwrap(), Some(pv[0]));

        // A back pointer to follow needs the original B-rep and a known key.
        let (poly, ..) = build(true);
        assert!(matches!(
            poly.destroy(),
            Err(SolidError::InvalidInput { .. })
        ));
        let (poly, mut b, ..) = build(true);
        let none: &dyn Fn(ObjectKey) -> Option<VertexId> = &|_| None;
        assert!(matches!(
            poly.destroy_with_original(Some((&mut b, none))),
            Err(SolidError::InvalidInput { .. })
        ));

        // No original vertices: nothing to clear.
        let (poly, ..) = square(&k);
        poly.destroy().unwrap();
    }

    #[test]
    fn square_topology_and_normal() {
        let k = Kernel::default();
        let (mut b, f, l, es) = square(&k);
        assert_eq!(b.loop_poly_edges(l).unwrap(), es);
        assert_eq!(b.edge_cw_poly_edge(es[0]).unwrap(), Some(es[3]));
        assert_eq!(
            b.edge_end_poly_vertex(es[3]).unwrap(),
            b.edge_start_poly_vertex(es[0]).unwrap()
        );
        let (n, deg) = b.face_normal(&k, f, false, true).unwrap();
        assert!(!deg);
        assert_eq!(n, Vec3::new(0.0, 0.0, 1.0));
        assert_eq!(b.first_poly_face().unwrap(), Some(f));
        let bb = b.face_bounding_box(f).unwrap();
        assert!((bb.max().x - (1.0 + 1.0e-5)).abs() < 1e-15);
    }

    #[test]
    fn containment() {
        let k = Kernel::default();
        let (mut b, f, l, _) = square(&k);
        let c =
            |b: &mut PolyBrep, p: Vec3, d3| b.loop_contains_point(&k, l, p, 1.0e-6, d3).unwrap();
        assert_eq!(
            c(&mut b, Vec3::new(0.5, 0.5, 0.0), false),
            PolyContainment::Inside
        );
        assert_eq!(
            c(&mut b, Vec3::new(0.5, 0.5, 0.0), true),
            PolyContainment::Inside
        );
        assert_eq!(
            c(&mut b, Vec3::new(1.5, 0.5, 0.0), true),
            PolyContainment::Outside
        );
        assert_eq!(
            c(&mut b, Vec3::new(1.0, 0.5, 0.0), false),
            PolyContainment::OnBoundary
        );
        assert!(b
            .face_point_in_polygon(&k, f, Vec3::new(0.2, 0.2, 0.0), false)
            .unwrap());
    }

    #[test]
    fn edge_set_aux_data_rejects_invalid_replacement_without_mutation() {
        let k = Kernel::default();
        for has_old in [false, true] {
            for deleted in [false, true] {
                let (mut b, _, l, es) = square(&k);
                let old = if has_old {
                    let a = b.add_aux_data(Vec3::ZERO, Vec2::new(0.0, 0.0)).unwrap();
                    b.edge_set_aux_data(es[0], Some(a)).unwrap();
                    Some(a)
                } else {
                    None
                };
                let invalid = if deleted {
                    let a = b.add_aux_data(Vec3::ZERO, Vec2::new(0.0, 0.0)).unwrap();
                    b.aux_delete_if_no_users(a).unwrap();
                    a
                } else {
                    PolyAuxId::from_index(u32::MAX)
                };
                let before = b.clone();
                assert!(matches!(
                    b.edge_set_aux_data(es[0], Some(invalid)),
                    Err(SolidError::InvalidInput { .. })
                ));
                assert_eq!(b, before);

                b.delete_edge(es[0]).unwrap();
                assert_eq!(b.loop_poly_edges(l).unwrap(), es[1..]);
                assert!(b.edge_aux_data(es[0]).is_err());
                if let Some(a) = old {
                    assert!(b.aux_data(a).is_err());
                }
            }
        }
    }

    #[test]
    fn edge_set_aux_data_same_live_id_preserves_counts() {
        let k = Kernel::default();
        let (mut b, _, _, es) = square(&k);
        let a = b.add_aux_data(Vec3::ZERO, Vec2::new(0.0, 0.0)).unwrap();
        b.edge_set_aux_data(es[0], Some(a)).unwrap();
        assert_eq!(b.aux_data(a).unwrap().num_users(), 1);
        let before = b.clone();
        b.edge_set_aux_data(es[0], Some(a)).unwrap();
        assert_eq!(b, before);
        assert_eq!(b.aux_data(a).unwrap().num_users(), 1);
    }

    #[test]
    fn edge_set_aux_data_replacement_deletes_exclusively_owned_record() {
        let k = Kernel::default();
        let (mut b, _, _, es) = square(&k);
        let old = b.add_aux_data(Vec3::ZERO, Vec2::new(0.0, 0.0)).unwrap();
        let new = b.add_aux_data(Vec3::ZERO, Vec2::new(1.0, 1.0)).unwrap();
        b.edge_set_aux_data(es[0], Some(old)).unwrap();
        b.edge_set_aux_data(es[0], Some(new)).unwrap();
        assert_eq!(b.edge_aux_data(es[0]).unwrap(), Some(new));
        assert!(b.aux_data(old).is_err());
        assert_eq!(b.aux_data(new).unwrap().num_users(), 1);
    }

    #[test]
    fn edge_set_aux_data_shared_record_survives_until_last_user_clears() {
        let k = Kernel::default();
        let (mut b, _, _, es) = square(&k);
        let a = b.add_aux_data(Vec3::ZERO, Vec2::new(0.0, 0.0)).unwrap();
        b.edge_set_aux_data(es[0], Some(a)).unwrap();
        b.edge_set_aux_data(es[1], Some(a)).unwrap();
        assert_eq!(b.aux_data(a).unwrap().num_users(), 2);
        b.edge_set_aux_data(es[0], None).unwrap();
        assert_eq!(b.edge_aux_data(es[0]).unwrap(), None);
        assert_eq!(b.edge_aux_data(es[1]).unwrap(), Some(a));
        assert_eq!(b.aux_data(a).unwrap().num_users(), 1);
        b.edge_set_aux_data(es[1], None).unwrap();
        assert_eq!(b.edge_aux_data(es[1]).unwrap(), None);
        assert!(b.aux_data(a).is_err());
    }

    #[test]
    fn delete_edge_unlinks() {
        let k = Kernel::default();
        let (mut b, _, l, es) = square(&k);
        b.link_radials(&[es[0], es[2]]).unwrap();
        let v0 = b.edge_start_poly_vertex(es[0]).unwrap().unwrap();
        b.delete_edge(es[0]).unwrap();
        assert_eq!(b.loop_poly_edges(l).unwrap(), vec![es[1], es[2], es[3]]);
        assert_eq!(b.edge_radial(es[2]).unwrap(), None);
        assert!(b.vertex_starting_poly_edges(v0).unwrap().is_empty());
        assert!(b.edge_tolerance(es[0]).is_err());
    }

    #[test]
    fn original_face_context_is_required_only_after_changed_enabled_assignment() {
        let k = Kernel::default();
        let (mut poly, face, _, _) = square(&k);
        poly.face_set_original_face(face, None, true, None).unwrap();
        poly.face_set_original_face(face, Some(ObjectKey(1)), false, None)
            .unwrap();
        // Same original is a no-op even when propagation is subsequently enabled.
        poly.face_set_original_face(face, Some(ObjectKey(1)), true, None)
            .unwrap();
        assert!(matches!(
            poly.face_set_original_face(face, Some(ObjectKey(2)), true, None),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(poly.face_original_face(face).unwrap(), Some(ObjectKey(2)));
        // A failed notification still leaves the new key assigned.
        poly.face_set_original_face(face, Some(ObjectKey(2)), true, None)
            .unwrap();
        poly.face_set_original_face(face, None, true, None).unwrap();
        assert_eq!(poly.face_original_face(face).unwrap(), None);
    }

    #[test]
    fn original_face_copy_uses_real_notification_and_shared_attribute_lifetimes() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::geom::context::MarkType;
        use crate::topology::topology::Topology;
        use crate::topology::{Face, Shell};
        use crate::EntityRef;

        let k = Kernel::default();
        for composite in [false, true] {
            let (mut poly, plain, _, _) = square(&k);
            let face = if composite {
                poly.add_cpoly_face(plain).unwrap()
            } else {
                plain
            };
            let mut source = Brep::new();
            let shell = source.add_shell_record(Shell::default()).unwrap();
            let source_face = source.add_face_record(Face::new(shell)).unwrap();
            let from = ObjectKey(1);
            let to = ObjectKey(2);
            let key_of = |entity| {
                assert_eq!(entity, EntityRef::Face(source_face));
                ObjectRef {
                    type_code: crate::topology::face::p2::TYPE,
                    key: from,
                }
            };
            let context = Context::default();
            let mut src_record = Topology::new();
            src_record.set_all_flags(16);
            src_record.mark(Some(&context), MarkType::Mark);
            src_record.mark(Some(&context), MarkType::MarkIo);
            let mut dst_record = Topology::new();
            dst_record.set_all_flags(2);
            dst_record.mark(Some(&context), MarkType::Mark);
            let destination_io_mark = dst_record.get_mark(MarkType::MarkIo);
            let mut records =
                crate::topology::topology::NotifyRecords::from(std::collections::BTreeMap::from([
                    (from, src_record),
                    (to, dst_record),
                ]));
            let mut attributes = AttributeStore::new();
            let long = attributes
                .insert(Attribute::long(501, 41, Behavior::Copy))
                .unwrap();
            let color = attributes
                .insert(Attribute::color(502, Vec3::X, Behavior::Reference))
                .unwrap();
            let temp = attributes
                .insert(Attribute::long(503, 81, Behavior::Temp))
                .unwrap();
            for h in [long, color, temp] {
                attributes.add_attribute(from, h).unwrap();
            }
            let mut env = PolyFaceCopyEnv {
                source_brep: &mut source,
                source_face,
                notify: crate::topology::edge::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: None, // legitimate null context: real state still supplied
                    key_of: &key_of,
                },
                destination: ObjectRef {
                    type_code: if composite {
                        PolyObjectKind::CPolyFace
                    } else {
                        PolyObjectKind::Face
                    }
                    .type_code(),
                    key: to,
                },
            };
            poly.face_set_original_face(face, Some(from), true, Some(&mut env))
                .unwrap();
            assert_eq!(records[&to].all_flags(), 16);
            assert_eq!(records[&to].get_mark(MarkType::Mark), 0);
            assert_eq!(records[&to].get_mark(MarkType::MarkIo), destination_io_mark);
            let copied = attributes.find_attribute(to, 501).unwrap();
            assert_ne!(copied, long);
            assert_eq!(attributes.get(copied).unwrap().long_value(), Some(41));
            assert_eq!(attributes.find_attribute(to, 502), Some(color));
            assert_eq!(attributes.get(color).unwrap().users().len(), 2);
            assert_eq!(attributes.find_attribute(to, 503), None);
            attributes
                .get_mut(color)
                .unwrap()
                .set_vector3d_value(Vec3::Y)
                .unwrap();
            assert_eq!(
                attributes.get(color).unwrap().vector3d_value(),
                Some(Vec3::Y)
            );
            attributes.clear_attributes(from).unwrap();
            assert!(attributes.get(long).is_none());
            assert_eq!(attributes.get(copied).unwrap().long_value(), Some(41));
            assert_eq!(attributes.get(color).unwrap().users(), &[to]);
            attributes.clear_attributes(to).unwrap();
            assert!(attributes.get(copied).is_none());
            assert!(attributes.get(color).is_none());
        }
    }

    #[test]
    fn original_face_copy_rejects_inconsistent_identities_after_assignment() {
        use crate::topology::topology::Topology;
        use crate::topology::{Face, Shell};

        let k = Kernel::default();
        // Wrong original key, wrong source type, wrong destination type, key collision,
        // missing source record and missing destination record are distinct errors.
        for invalid in 0..6 {
            let (mut poly, face, _, _) = square(&k);
            let mut source = Brep::new();
            let shell = source.add_shell_record(Shell::default()).unwrap();
            let source_face = source.add_face_record(Face::new(shell)).unwrap();
            let mut records =
                crate::topology::topology::NotifyRecords::from(std::collections::BTreeMap::from([
                    (ObjectKey(1), Topology::new()),
                    (ObjectKey(2), Topology::new()),
                ]));
            if invalid == 4 {
                records.remove(&ObjectKey(1));
            }
            if invalid == 5 {
                records.remove(&ObjectKey(2));
            }
            let mut attributes = AttributeStore::new();
            let key_of = |_| ObjectRef {
                type_code: if invalid == 1 {
                    PolyObjectKind::Face.type_code()
                } else {
                    crate::topology::face::p2::TYPE
                },
                key: ObjectKey(1),
            };
            let mut env = PolyFaceCopyEnv {
                source_brep: &mut source,
                source_face,
                notify: crate::topology::edge::NotifyEnv {
                    records: &mut records,
                    attributes: &mut attributes,
                    context: None,
                    key_of: &key_of,
                },
                destination: ObjectRef {
                    type_code: if invalid == 2 {
                        PolyObjectKind::Brep.type_code()
                    } else {
                        PolyObjectKind::Face.type_code()
                    },
                    key: ObjectKey(if invalid == 3 { 1 } else { 2 }),
                },
            };
            let original = Some(ObjectKey(if invalid == 0 { 9 } else { 1 }));
            assert!(matches!(
                poly.face_set_original_face(face, original, true, Some(&mut env)),
                Err(SolidError::InvalidInput { .. })
            ));
            assert_eq!(poly.face_original_face(face).unwrap(), original);
            assert!(attributes.attributes(ObjectKey(2)).is_empty());
        }
    }

    #[test]
    fn transform_scales_and_rejects_undefined() {
        let k = Kernel::default();
        let (mut b, f, _, _) = square(&k);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::new();
        let mut caches: CacheStore<()> = CacheStore::new();
        let mut env = PolyNotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            caches: &mut caches,
            context: None,
            this: ObjectRef {
                type_code: PolyObjectKind::Brep.type_code(),
                key: ObjectKey(1),
            },
        };
        let id = Axis2Placement::default();
        b.transform(&k, &mut env, &id, Some(Vec3::new(-2.0, 3.0, 4.0)))
            .unwrap();
        assert_eq!(b.poly_points().unwrap()[1], Vec3::new(-2.0, 0.0, 0.0));
        // winding kept: the normal follows the cofactor (sign of the scale parity)
        assert_eq!(b.face_stored_normal(f).unwrap(), Vec3::new(0.0, 0.0, -1.0));
        assert!((b.tolerance() - 4.0e-5).abs() < 1e-18);
        let r = b.transform(&k, &mut env, &id, Some(Vec3::new(1.0e19, 1.0, 1.0)));
        assert!(
            matches!(&r, Err(e) if e.upstream_status() == Some(1007)),
            "{r:?}"
        );
        let e = r.unwrap_err();
        assert_eq!(e.query_failure(), Some(&QueryFailure::UndefinedScale));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    #[test]
    fn upstream_quirks() {
        let k = Kernel::default();
        let (b, f, _, _) = square(&k);
        // pseudo box without a point array dereferences null upstream
        assert!(b.calculate_bounding_box(true, None, false, None).is_err());
        assert!(b.poly_edges(Some(ObjectKey(3))).is_err());
        let mut b = b;
        let c = b.add_cpoly_face(f).unwrap();
        // removing a non-member removes nothing (WR-81)
        b.cpoly_remove_poly_face(c, PolyFaceId::from_index(99))
            .unwrap();
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f]);
    }

    #[test]
    fn nested_composite_rejected() {
        let k = Kernel::default();
        let (mut b, f, _, _) = square(&k);
        let c = b.add_cpoly_face(f).unwrap();
        // a composite inside itself (or another composite) would recurse without bound
        assert!(b.cpoly_add_poly_face(c, c, false).is_err());
        assert!(b.cpoly_add_poly_face(c, c, true).is_err());
        assert!(b.add_cpoly_face(c).is_err());
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f]);
        assert_eq!(b.face_poly_edges(c).unwrap().len(), 4);
        assert!(b.face_bounding_box(c).is_ok());
        assert!(b.face_normal(&k, c, true, true).is_ok());
    }

    #[test]
    fn degeneracy_resolves_real_face_but_not_an_opaque_key() {
        let k = Kernel::default();
        let (mut poly, face, _, edges) = square(&k);
        let edge = edges[0];
        poly.face_set_original_face(face, Some(ObjectKey(7)), false, None)
            .unwrap();
        poly.set_ok_back_ptrs(true);
        assert!(poly
            .edge_is_degenerate(&k, edge, Some(0.5))
            .is_err_and(|e| e.is_unported()));

        let mut owner = Brep::new();
        let shell = owner
            .add_shell_record(crate::topology::Shell::default())
            .unwrap();
        let f = owner
            .add_face_record(crate::topology::Face::new(shell))
            .unwrap();
        // A resolved face without geometry takes upstream's no-surface branch.
        assert!(!poly
            .edge_is_degenerate_with_owner(&k, edge, Some(0.5), |_| Some((&owner, f)))
            .unwrap());
        owner.face_mut(f).unwrap().surface = Some(crate::surface::surface::Surface::from(
            crate::surface::plane::Plane::new(
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec2::new(0.25, 1.0),
                &crate::geom::extent2d::Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            ),
        ));
        assert!(poly
            .edge_is_degenerate_with_owner(&k, edge, Some(0.5), |_| Some((&owner, f)))
            .unwrap());
        assert!(poly
            .edge_is_degenerate_with_owner(&k, edge, Some(0.5), |_| Some((
                &owner,
                FaceId::from_index(u32::MAX)
            )))
            .is_err());

        poly.set_ok_back_ptrs(false);
        assert!(!poly
            .edge_is_degenerate_with_owner(&k, edge, Some(0.5), |_| panic!(
                "invalid back pointers must not resolve the owner"
            ))
            .unwrap());
    }

    #[test]
    fn kinds_and_helpers() {
        assert!(PolyObjectKind::CPolyFace.is_kind_of(PolyObjectKind::Face.type_code()));
        assert!(PolyObjectKind::Face.is_kind_of(OWNING_TOPOLOGY_TYPE));
        assert!(!PolyObjectKind::Edge.is_kind_of(OWNING_TOPOLOGY_TYPE));
        assert!(PolyObjectKind::Brep.is_kind_of(a_object::SAG_TYPE));
        assert_eq!(PolyObjectKind::Loop.class_string(), "SmPolyLoop");
        assert_eq!(PolyObjectKind::Vertex.type_string(), "SmPolyVertex_TYPE");
        assert!(is_uniform_positive_scale(Vec3::new(2.0, 2.0, 2.0)));
        assert!(!is_uniform_positive_scale(Vec3::new(-2.0, -2.0, -2.0)));
        assert!(!is_uniform_positive_scale(Vec3::new(2.0, 2.0, 3.0)));
        assert!(matches!(
            report_invalid_transform_input("bad scale"),
            SolidError::InvalidInput {
                reason: "bad scale",
                ..
            }
        ));
        let mut d = DisplayList::new(3);
        assert_eq!(d.set_display_list_id(7), 3);
        assert_eq!(d.display_list_id(), 7);
    }

    #[test]
    fn wr81_remove_poly_face_non_member() {
        let k = Kernel::default();
        let (mut b, f1, _, _) = square(&k);
        let shell = b.face_poly_shell(f1).unwrap().unwrap();
        let f2 = b.add_face(&k, shell, 1.0e-5, None).unwrap();
        let c = b.add_cpoly_face(f1).unwrap();
        b.cpoly_add_poly_face(c, f2, false).unwrap();
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f1, f2]);

        // Removing a non-member does not remove anything (WR-81)
        let non_member = PolyFaceId::from_index(999);
        b.cpoly_remove_poly_face(c, non_member).unwrap();
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f1, f2]);

        // Valid member removal works
        b.cpoly_remove_poly_face(c, f1).unwrap();
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f2]);

        // Trigger 1: removing a removed member a second time does not remove the remaining member
        b.cpoly_remove_poly_face(c, f1).unwrap();
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f2]);

        // Trigger 2: deleting a face after removing it from composite does not remove remaining members
        b.delete_face(f1).unwrap();
        assert_eq!(b.cpoly_faces_of_composite(c).unwrap(), vec![f2]);
    }

    fn add_wr82_triangle_face(
        k: &Kernel,
        pb: &mut PolyBrep,
        shell: PolyShellId,
        pts: &[Point3; 3],
        tol: f64,
    ) -> (PolyFaceId, PolyLoopId, [PolyEdgeId; 3]) {
        let f = pb
            .add_face(k, shell, tol, Some(Vec3::new(0.0, 0.0, 1.0)))
            .unwrap();
        let vs = [
            pb.add_vertex(k, pts[0], tol).unwrap(),
            pb.add_vertex(k, pts[1], tol).unwrap(),
            pb.add_vertex(k, pts[2], tol).unwrap(),
        ];
        let lp = pb.start_poly_edge_loop(f).unwrap();
        let es = [
            pb.add_poly_edge(k, lp, tol, pts[0], pts[1], vs[0]).unwrap(),
            pb.add_poly_edge(k, lp, tol, pts[1], pts[2], vs[1]).unwrap(),
            pb.add_poly_edge(k, lp, tol, pts[2], pts[0], vs[2]).unwrap(),
        ];
        pb.finish_poly_edge_loop(lp).unwrap();
        let (normal, degenerate) = pb.face_normal(k, f, true, true).unwrap();
        assert!(!degenerate);
        for v in vs {
            pb.vertex_add_face_normal(v, normal).unwrap();
        }
        (f, lp, es)
    }

    #[test]
    fn wr82_rejects_self_and_nested_composite_faces_preserving_state() {
        let k = Kernel::default();
        let tol = 1.0e-5;
        let mut pb = PolyBrep::new(&k, tol);
        let region = pb.add_region().unwrap();
        let shell = pb.add_shell(region).unwrap();
        let (f1, l1, es1) = add_wr82_triangle_face(
            &k,
            &mut pb,
            shell,
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            tol,
        );
        let (f2, l2, es2) = add_wr82_triangle_face(
            &k,
            &mut pb,
            shell,
            &[
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            tol,
        );

        let c1 = pb.add_cpoly_face(f1).unwrap();
        let c2 = pb.add_cpoly_face(f2).unwrap();
        assert_eq!(pb.cpoly_faces(), vec![c1, c2]);
        assert_eq!(pb.face_cpoly_face(f1).unwrap(), Some(c1));
        assert_eq!(pb.face_cpoly_face(f2).unwrap(), Some(c2));
        assert_eq!(pb.face_cpoly_face(c1).unwrap(), Some(c1));
        assert_eq!(pb.face_cpoly_face(c2).unwrap(), Some(c2));
        assert_eq!(pb.cpoly_faces_of_composite(c1).unwrap(), vec![f1]);
        assert_eq!(pb.cpoly_faces_of_composite(c2).unwrap(), vec![f2]);

        let snapshot = pb.clone();
        let slot_count = pb.face_slot_count();

        // SmCPolyFace(c1): composite source face is rejected without allocating a
        // dangling composite or overwriting c1's self back-pointer.
        assert!(matches!(
            pb.add_cpoly_face(c1),
            Err(SolidError::InvalidInput {
                operation: "query::poly::PolyBrep::add_cpoly_face",
                reason: "a composite poly face cannot be a member of a composite poly face",
            })
        ));
        assert_eq!(pb.cpoly_faces(), vec![c1, c2]);
        assert_eq!(pb.face_slot_count(), slot_count);
        assert_eq!(pb.face_cpoly_face(c1).unwrap(), Some(c1));
        assert_eq!(pb, snapshot);

        // c1->AddPolyFace(c1): exact WR-82 self-cycle trigger (both duplicate modes).
        for allow_duplicates in [false, true] {
            assert!(matches!(
                pb.cpoly_add_poly_face(c1, c1, allow_duplicates),
                Err(SolidError::InvalidInput {
                    operation: "query::poly::PolyBrep::cpoly_add_poly_face",
                    reason: "a composite poly face cannot be a member of a composite poly face",
                })
            ));
        }
        assert_eq!(pb.cpoly_faces_of_composite(c1).unwrap(), vec![f1]);
        assert_eq!(pb.face_cpoly_face(c1).unwrap(), Some(c1));
        assert_eq!(pb, snapshot);

        // c1->AddPolyFace(c2) and c2->AddPolyFace(c1): nested / mutual 2-cycle rejected,
        // leaving c2's back-pointer and member list [f2] untouched.
        assert!(matches!(
            pb.cpoly_add_poly_face(c1, c2, false),
            Err(SolidError::InvalidInput {
                operation: "query::poly::PolyBrep::cpoly_add_poly_face",
                reason: "a composite poly face cannot be a member of a composite poly face",
            })
        ));
        assert_eq!(pb.face_cpoly_face(c2).unwrap(), Some(c2));
        assert_eq!(pb.cpoly_faces_of_composite(c2).unwrap(), vec![f2]);
        assert_eq!(pb.cpoly_faces_of_composite(c1).unwrap(), vec![f1]);

        assert!(matches!(
            pb.cpoly_add_poly_face(c2, c1, true),
            Err(SolidError::InvalidInput {
                operation: "query::poly::PolyBrep::cpoly_add_poly_face",
                reason: "a composite poly face cannot be a member of a composite poly face",
            })
        ));
        assert_eq!(pb.face_cpoly_face(c1).unwrap(), Some(c1));
        assert_eq!(pb.face_cpoly_face(c2).unwrap(), Some(c2));
        assert_eq!(pb.cpoly_faces_of_composite(c1).unwrap(), vec![f1]);
        assert_eq!(pb.cpoly_faces_of_composite(c2).unwrap(), vec![f2]);
        assert_eq!(pb, snapshot);

        // Non-composite target and unknown face ids are also rejected without mutation.
        assert!(matches!(
            pb.cpoly_add_poly_face(f1, f2, false),
            Err(SolidError::InvalidInput { .. })
        ));
        let unknown = PolyFaceId::from_index(999);
        assert!(matches!(
            pb.add_cpoly_face(unknown),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            pb.cpoly_add_poly_face(c1, unknown, false),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(pb, snapshot);

        // Composite queries on c1 and c2 still terminate cleanly after rejected cycles.
        assert_eq!(pb.face_poly_loops(c1).unwrap(), vec![l1]);
        assert_eq!(pb.face_poly_loops(c2).unwrap(), vec![l2]);
        assert_eq!(pb.face_poly_edges(c1).unwrap(), es1.to_vec());
        assert_eq!(pb.face_poly_edges(c2).unwrap(), es2.to_vec());
        assert_eq!(
            pb.face_normal(&k, c1, false, false).unwrap(),
            (Vec3::new(0.0, 0.0, 1.0), false)
        );
        assert_eq!(
            pb.face_normal(&k, c2, false, false).unwrap(),
            (Vec3::new(0.0, 0.0, 1.0), false)
        );
        assert!(pb.face_bounding_box(c1).is_ok());
        assert!(pb.face_bounding_box(c2).is_ok());
        assert!(!pb.face_ok_back_ptrs(c1).unwrap());
        assert!(!pb.face_ok_back_ptrs(c2).unwrap());
    }

    #[test]
    fn wr82_valid_multi_face_composite_queries_succeed() {
        let k = Kernel::default();
        let tol = 1.0e-5;
        let mut pb = PolyBrep::new(&k, tol);
        let region = pb.add_region().unwrap();
        let shell = pb.add_shell(region).unwrap();
        let (f1, l1, es1) = add_wr82_triangle_face(
            &k,
            &mut pb,
            shell,
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            tol,
        );
        let (f2, _, _) = add_wr82_triangle_face(
            &k,
            &mut pb,
            shell,
            &[
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            tol,
        );
        let (f3, l3, es3) = add_wr82_triangle_face(
            &k,
            &mut pb,
            shell,
            &[
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(1.0, 2.0, 0.0),
            ],
            tol,
        );

        pb.set_ok_back_ptrs(true);
        let c1 = pb.add_cpoly_face(f1).unwrap();
        pb.cpoly_add_poly_face(c1, f3, false).unwrap();
        // Re-adding f3 with allow_duplicates = false keeps the member list unique.
        pb.cpoly_add_poly_face(c1, f3, false).unwrap();

        assert_eq!(pb.cpoly_faces_of_composite(c1).unwrap(), vec![f1, f3]);
        assert_eq!(pb.face_cpoly_face(f1).unwrap(), Some(c1));
        assert_eq!(pb.face_cpoly_face(f3).unwrap(), Some(c1));
        assert_eq!(pb.face_cpoly_face(f2).unwrap(), None);
        assert_eq!(pb.face_cpoly_face(c1).unwrap(), Some(c1));

        let expected_edges: Vec<PolyEdgeId> = es1.into_iter().chain(es3).collect();
        assert_eq!(pb.face_poly_edges(c1).unwrap(), expected_edges);
        assert_eq!(pb.face_poly_loops(c1).unwrap(), vec![l1, l3]);
        assert_eq!(
            pb.face_normal(&k, c1, true, true).unwrap(),
            (Vec3::new(0.0, 0.0, 1.0), false)
        );

        let bb_f1 = pb.face_bounding_box(f1).unwrap();
        let bb_f3 = pb.face_bounding_box(f3).unwrap();
        let bb_c1 = pb.face_bounding_box(c1).unwrap();
        assert_eq!(bb_c1, bb_f1.union(&bb_f3));
        assert_eq!(bb_c1.min(), Vec3::new(-tol, -tol, -tol));
        assert_eq!(bb_c1.max(), Vec3::new(3.0 + tol, 2.0 + tol, tol));

        assert!(pb.face_ok_back_ptrs(c1).unwrap());

        let (sphere_center, sphere_radius) = pb.face_compute_sphere_bound(c1, true).unwrap();
        assert_eq!(sphere_center, Vec3::new(1.0, 0.5, 0.0));
        assert!((sphere_radius - (crate::geom::vector3d::sqrt(4.25) + tol)).abs() <= 1.0e-15);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
