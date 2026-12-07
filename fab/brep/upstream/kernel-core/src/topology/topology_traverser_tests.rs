
    use super::*;

    /// One ray of `is_inner_shell`: hits within a face's tolerance of the start are not
    /// counted, limit root or not; every other hit that is no limit root is counted as
    /// upstream counts it (whatever its contact); a counted limit root abandons the ray.
    #[test]
    fn a_counted_limit_root_abandons_the_ray_and_a_start_hit_does_not() {
        let (limit, plain) = (true, false);
        let counts = |forward, backward| RayCount::Counts { forward, backward };
        assert_eq!(
            ray_count(&[
                (1e-3, vec![(5.0, plain), (-2.0, plain)]),
                (1e-2, vec![(7.0, plain)])
            ]),
            counts(2, 1)
        );
        assert_eq!(
            ray_count(&[(1e-3, vec![(5e-4, limit), (3.0, plain)])]),
            counts(1, 0)
        );
        assert_eq!(ray_count(&[(1e-3, vec![(-5e-4, limit)])]), counts(0, 0));
        assert_eq!(
            ray_count(&[(1e-3, vec![(3.0, plain)]), (1e-3, vec![(4.0, limit)])]),
            RayCount::Abandoned
        );
        assert_eq!(
            ray_count(&[(1e-3, vec![(-4.0, limit)])]),
            RayCount::Abandoned
        );
    }

    /// The rays of `is_inner_shell` in order: a ray with an odd count ahead and an even one
    /// behind (or one hit) decides; an abandoned ray decides nothing and leaves no counts, so
    /// samples that are all abandoned end in the shell's undecided side with no counts (the
    /// error `is_inner_shell` returns), and an abandoned last ray hides the counts of the ray
    /// before it from the checks after the samples, which read the last ray's.
    #[test]
    fn abandoned_rays_decide_nothing_and_reach_no_check() {
        let undecided = |r: Result<bool>| match r {
            Err(e) => format!("{e:?}"),
            Ok(v) => panic!("decided {v}"),
        };
        let mut rays = ShellRays::default();
        assert_eq!(rays.ray(RayCount::Abandoned), None);
        assert_eq!(rays.ray(RayCount::Abandoned), None);
        let none = undecided(rays.after_samples());
        assert!(none.contains("forward: 0, backward: 0"), "{none}");
        let mut rays = ShellRays::default();
        assert_eq!(
            rays.ray(RayCount::Counts {
                forward: 2,
                backward: 2
            }),
            None
        );
        assert_eq!(rays.ray(RayCount::Abandoned), None);
        let none = undecided(rays.after_samples());
        assert!(none.contains("forward: 0, backward: 0"), "{none}");
        let mut rays = ShellRays::default();
        assert_eq!(rays.ray(RayCount::Abandoned), None);
        assert_eq!(
            rays.ray(RayCount::Counts {
                forward: 3,
                backward: 0
            }),
            Some(true)
        );
        assert_eq!(
            rays.ray(RayCount::Counts {
                forward: 0,
                backward: 1
            }),
            Some(false)
        );
        assert_eq!(
            rays.ray(RayCount::Counts {
                forward: 1,
                backward: 1
            }),
            None
        );
    }
    use crate::geom::context::MarkType;
    use crate::topology::{Edgeuse, EdgeuseOwner, Vertexuse, VertexuseOwner};

    #[test]
    fn face_edges_deduplicates_within_each_loop_but_retains_cross_loop_repeats() {
        use crate::topology::{Faceuse, Loopuse, LoopuseStart};
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let face = b.add_face(shell).unwrap();
        let fu = b
            .add_faceuse_record(Faceuse {
                face: Some(face),
                ..Faceuse::default()
            })
            .unwrap();
        b.face_mut(face).unwrap().faceuse = Some(fu);
        let v = b.add_vertex(Vec3::ZERO).unwrap();
        let edge = b.add_edge(v, v).unwrap();
        for _ in 0..2 {
            let lu = b
                .add_loopuse_record(Loopuse {
                    faceuse: Some(fu),
                    ..Loopuse::default()
                })
                .unwrap();
            let a = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    owner: EdgeuseOwner::Loopuse(Some(lu)),
                    ..Edgeuse::default()
                })
                .unwrap();
            let z = b
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    owner: EdgeuseOwner::Loopuse(Some(lu)),
                    ccw: Some(a),
                    cw: Some(a),
                    ..Edgeuse::default()
                })
                .unwrap();
            b.edgeuse_mut(a).unwrap().ccw = Some(z);
            b.edgeuse_mut(a).unwrap().cw = Some(z);
            b.loopuse_mut(lu).unwrap().start = LoopuseStart::Edgeuse(Some(a));
            b.faceuse_mut(fu).unwrap().loopuses.push(lu);
        }
        assert_eq!(face_edges(&b, face).unwrap(), [edge, edge]);
    }

    #[test]
    fn long_wire_chain_uses_no_recursion_and_keeps_depth_first_order() {
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let mut previous = b.add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        let n = 6000;
        for i in 0..n {
            let next = b.add_vertex(Vec3::new(f64::from(i + 1), 0.0, 0.0)).unwrap();
            let e = b.add_edge(previous, next).unwrap();
            for (v, orientation) in [(previous, OrientType::Same), (next, OrientType::Opposite)] {
                let eu = b
                    .add_edgeuse_record(Edgeuse {
                        edge: Some(e),
                        owner: EdgeuseOwner::Shell(Some(shell)),
                        orientation,
                        ..Edgeuse::default()
                    })
                    .unwrap();
                let vu = b
                    .add_vertexuse_record(Vertexuse {
                        vertex: Some(v),
                        owner: VertexuseOwner::Edgeuse(Some(eu)),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
                b.vertex_mut(v).unwrap().vertexuses.push(vu);
                b.edge_mut(e).unwrap().edgeuses.push(eu);
            }
            previous = next;
        }
        let mut k = Kernel::default();
        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            MarkType::Mark2.code(),
        )
        .unwrap();
        let mut marks = Marks::default();
        let mut edges = Vec::new();
        let mut vertices = Vec::new();
        collect_wire_edges(
            &k,
            &b,
            &mut marks,
            Some(EdgeId::from_index(0)),
            lock.mark_type(),
            &mut edges,
            Some(&mut vertices),
        )
        .unwrap();
        assert_eq!(edges.len(), n as usize);
        assert_eq!(vertices.len(), n as usize + 1);
        assert!(edges
            .iter()
            .enumerate()
            .all(|(i, e)| e.index() as usize == i));
        assert!(vertices
            .iter()
            .enumerate()
            .all(|(i, v)| v.index() as usize == i));
    }

    #[test]
    fn a_shell_walk_asked_about_vertices_ends_at_the_last_of_them() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 20.0, 30.0)
            .unwrap();
        let vertices = b.vertex_list().to_vec();
        assert_eq!(vertices.len(), 8);
        let start = vertices[0];
        let shell = vertexuse::shell(&b, vertex::vertexuses(&b, start).unwrap()[0])
            .unwrap()
            .unwrap();
        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();
        // the faces a walk asked about `asked` marks, the vertices it marks, those it leaves
        let mut walk = |asked: &[VertexId]| {
            let mut marks = Marks::default();
            let mut left: BTreeSet<VertexId> = asked.iter().copied().collect();
            let before = k.work_counters.shell_traversal_faces();
            shell_traversal_to_vertices(&mut k, &b, &mut marks, start, shell, &mut left, &lock)
                .unwrap();
            let faces = k.work_counters.shell_traversal_faces() - before;
            let marked = vertices
                .iter()
                .filter(|&&v| marks.is_marked(&k, Entity::Vertex(v), lock.mark_type()))
                .count();
            (faces, marked, left)
        };
        // nothing asked: everything the shell joins to the start, as `shell_traversal`
        assert_eq!(walk(&[]), (6, 8, BTreeSet::new()));
        // the start alone: the face of its first use, and no further
        assert_eq!(walk(&[start]), (1, 1, BTreeSet::new()));
        // every vertex: each one marked, as the whole walk marks them
        let (_, marked, left) = walk(&vertices);
        assert_eq!((marked, left), (8, BTreeSet::new()));
        // a vertex the shell does not join is left, after the whole walk
        let stray = VertexId::from_index(u32::MAX);
        assert_eq!(walk(&[start, stray]), (6, 8, BTreeSet::from([stray])));
    }

    #[test]
    fn wire_split_check_detects_connected_and_split_wire_components() {
        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let region = b.infinite_region();
        // Build two disconnected 2-edge wire chains in the same shell (simulating the state
        // right after removing a bridging wire edge between two vertices of a shell).
        let shell = b.add_shell().unwrap();
        if let Some(r) = region {
            b.shell_mut(shell).unwrap().region = Some(r);
            b.region_mut(r).unwrap().shells.push(shell);
        }
        let add_wire = |b: &mut Brep, v1: VertexId, v2: VertexId| -> EdgeId {
            let e = b.add_edge(v1, v2).unwrap();
            for (v, orientation) in [(v1, OrientType::Same), (v2, OrientType::Opposite)] {
                let eu = b
                    .add_edgeuse_record(Edgeuse {
                        edge: Some(e),
                        owner: EdgeuseOwner::Shell(Some(shell)),
                        orientation,
                        ..Edgeuse::default()
                    })
                    .unwrap();
                let vu = b
                    .add_vertexuse_record(Vertexuse {
                        vertex: Some(v),
                        owner: VertexuseOwner::Edgeuse(Some(eu)),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
                b.vertex_mut(v).unwrap().vertexuses.push(vu);
                b.edge_mut(e).unwrap().edgeuses.push(eu);
            }
            e
        };
        let v0 = b.add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let v2 = b.add_vertex(Vec3::new(2.0, 0.0, 0.0)).unwrap();
        let v3 = b.add_vertex(Vec3::new(10.0, 0.0, 0.0)).unwrap();
        let v4 = b.add_vertex(Vec3::new(11.0, 0.0, 0.0)).unwrap();
        let _ = add_wire(&mut b, v0, v1);
        let _ = add_wire(&mut b, v1, v2);
        let _ = add_wire(&mut b, v3, v4);

        let mut lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();
        // v0 and v2 are connected through v1.
        assert!(matches!(
            shell_wire_split_check(&mut k, &b, v0, v2, shell, &lock).unwrap(),
            WireSplitCheck::Connected
        ));
        // v0 and v3 are in separate components of the same shell.
        assert!(matches!(
            shell_wire_split_check(&mut k, &b, v0, v3, shell, &lock).unwrap(),
            WireSplitCheck::Split {
                v1_has_faceuse: false,
                v1_first_edgeuse: Some(_),
                ..
            }
        ));
        // Add a longer chain on v0's side ending in a face use so v2's tiny wire component
        // (v3-v4) exhausts before v1's search reaches the face (`v1_exhausted == false`,
        // `v1_has_faceuse == false`).
        let v5 = b.add_vertex(Vec3::new(3.0, 0.0, 0.0)).unwrap();
        let v6 = b.add_vertex(Vec3::new(4.0, 0.0, 0.0)).unwrap();
        let _ = add_wire(&mut b, v2, v5);
        let _ = add_wire(&mut b, v5, v6);
        let f_id = b
            .add_face_record(crate::topology::Face::new(shell))
            .unwrap();
        let fu_id = b
            .add_faceuse_record(crate::topology::Faceuse {
                face: Some(f_id),
                shell: Some(shell),
                ..crate::topology::Faceuse::default()
            })
            .unwrap();
        let lu_id = b
            .add_loopuse_record(crate::topology::Loopuse {
                faceuse: Some(fu_id),
                ..crate::topology::Loopuse::default()
            })
            .unwrap();
        let vu_face = b
            .add_vertexuse_record(Vertexuse {
                vertex: Some(v6),
                owner: VertexuseOwner::Loopuse(Some(lu_id)),
                ..Vertexuse::default()
            })
            .unwrap();
        b.vertex_mut(v6).unwrap().vertexuses.push(vu_face);
        b.loopuse_mut(lu_id).unwrap().start =
            crate::topology::LoopuseStart::Vertexuse(Some(vu_face));
        b.faceuse_mut(fu_id).unwrap().loopuses.push(lu_id);
        assert!(matches!(
            shell_wire_split_check(&mut k, &b, v0, v3, shell, &lock).unwrap(),
            WireSplitCheck::Split {
                v1_exhausted: false,
                v1_has_faceuse: false,
                v1_first_edgeuse: Some(_),
            }
        ));
        lock.release(std::slice::from_mut(&mut k.context)).unwrap();
    }

    #[test]
    fn no_mark_is_rejected_and_dangling_ids_do_not_panic() {
        let k = Kernel::default();
        let b = Brep::new();
        let mut marks = Marks::default();
        assert!(collect_wire_edges(
            &k,
            &b,
            &mut marks,
            Some(EdgeId::from_index(u32::MAX)),
            MarkType::NoMark,
            &mut Vec::new(),
            None
        )
        .is_err());
        assert!(collect_faces(
            &k,
            &b,
            &mut marks,
            Some(FaceId::from_index(u32::MAX)),
            MarkType::Mark2,
            &mut Vec::new(),
            None,
            None
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
