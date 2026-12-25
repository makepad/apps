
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

    /// A wire chain `v0 - v1 - ...` in one shell, each edge with an edge use at each end; the
    /// use at `unlinked`'s end of its edge to the next vertex is left off that edge's list, so
    /// it has no mate: a link a walk cannot read.
    fn chain_with_an_unlinked_use(len: u32, unlinked: usize) -> (Brep, ShellId, Vec<VertexId>) {
        let mut b = Brep::new_with_infinite_region().unwrap();
        let region = b.infinite_region();
        let shell = b.add_shell().unwrap();
        if let Some(r) = region {
            b.shell_mut(shell).unwrap().region = Some(r);
            b.region_mut(r).unwrap().shells.push(shell);
        }
        let v: Vec<VertexId> = (0..len)
            .map(|i| b.add_vertex(Vec3::new(f64::from(i), 0.0, 0.0)).unwrap())
            .collect();
        for (i, pair) in v.windows(2).enumerate() {
            let e = b.add_edge(pair[0], pair[1]).unwrap();
            for (end, orientation) in [(pair[0], OrientType::Same), (pair[1], OrientType::Opposite)]
            {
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
                        vertex: Some(end),
                        owner: VertexuseOwner::Edgeuse(Some(eu)),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
                b.vertex_mut(end).unwrap().vertexuses.push(vu);
                if !(i == unlinked && end == pair[0]) {
                    b.edge_mut(e).unwrap().edgeuses.push(eu);
                }
            }
        }
        (b, shell, v)
    }

    /// What a face delete reads from a shell walk: the asked vertices it marked and those it
    /// left, or its error.
    type WalkAnswer = std::result::Result<(Vec<VertexId>, BTreeSet<VertexId>), String>;

    /// The answer of the walk a face delete runs (`shell_traversal_to_vertices`), then that of
    /// the breadth-first walk from `start` alone (`shell_connectivity` with `asked`).
    fn both_walk_answers(
        k: &mut Kernel,
        b: &Brep,
        shell: ShellId,
        start: VertexId,
        asked: &[VertexId],
        lock: &MarkLock,
    ) -> [WalkAnswer; 2] {
        let answer = |k: &Kernel, marks: &Marks, r: Result<()>, left| -> WalkAnswer {
            r.map(|()| {
                let marked = asked
                    .iter()
                    .copied()
                    .filter(|&v| marks.is_marked(k, Entity::Vertex(v), lock.mark_type()))
                    .collect();
                (marked, left)
            })
            .map_err(|e| format!("{e:?}"))
        };
        let mut marks = Marks::default();
        let mut left: BTreeSet<VertexId> = asked.iter().copied().collect();
        let r = shell_traversal_to_vertices(k, b, &mut marks, start, shell, &mut left, lock);
        let walk = answer(k, &marks, r, left);
        let mut marks = Marks::default();
        let mut left: BTreeSet<VertexId> = asked.iter().copied().collect();
        lock.new_mark(std::slice::from_mut(&mut k.context)).unwrap();
        let first_use = vertex::vertexuses(b, start).unwrap()[0];
        let r = shell_connectivity(
            k,
            b,
            &mut marks,
            first_use,
            shell,
            lock.mark_type(),
            &mut None,
            &mut None,
            &mut left,
        );
        [walk, answer(k, &marks, r, left)]
    }

    /// A walk from an asked vertex that meets a link it cannot read hands the question back to
    /// the walk from the start (bherbruck on #32446). Stopped there, it would still hold what
    /// it had reached; the start's walk would only join that and not walk past it, so an asked
    /// vertex beyond it was left out, and a face delete split the shell where the walk from the
    /// start reports the broken link. Asserts the answer (the asked vertices marked, those
    /// left, or the error) equals the breadth-first walk's from the start: its error when it
    /// reads the broken link, its answer when it ends before reaching it.
    #[test]
    fn a_broken_link_beside_an_asked_vertex_leaves_the_answer_to_the_walk_from_the_start() {
        let mut k = Kernel::default();
        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();
        // v1 is joined to the start by its first edge, its use on the edge to v2 has no mate,
        // and v5 lies past it
        let (b, shell, v) = chain_with_an_unlinked_use(6, 1);
        let [walk, from_start] = both_walk_answers(&mut k, &b, shell, v[0], &[v[1], v[5]], &lock);
        assert!(from_start.is_err(), "{from_start:?}");
        assert_eq!(walk, from_start);
        // the use without a mate past both asked vertices, beside v5: the walk from the start
        // marks both before it would read it
        let (b, shell, v) = chain_with_an_unlinked_use(7, 5);
        let [walk, from_start] = both_walk_answers(&mut k, &b, shell, v[0], &[v[1], v[5]], &lock);
        assert_eq!(from_start, Ok((vec![v[1], v[5]], BTreeSet::new())));
        assert_eq!(walk, from_start);
    }

    /// (#32446 review) Which broken links a walk reports depends on the order it visits: the walk
    /// from the start ends at the last asked vertex, as on `main`, and the meeting walk visits in
    /// another order. On a chain of 4 vertices whose use at v2 on the edge to v3 has no mate,
    /// asked from v2 about v0 and v2, the walk from the start reads that use first and reports
    /// it; the meeting walk joins v0 to v2 through v1 before it would, and answers that both are
    /// joined, which they are. What it keeps is what bherbruck's case broke: every vertex it
    /// marks is joined by links it read, and it leaves a vertex unjoined only after reading every
    /// link on the start's side.
    #[test]
    fn a_broken_link_off_the_joining_path_is_reported_only_by_a_walk_that_reads_it() {
        let mut k = Kernel::default();
        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();
        let (b, shell, v) = chain_with_an_unlinked_use(4, 2);
        let [walk, from_start] = both_walk_answers(&mut k, &b, shell, v[2], &[v[0], v[2]], &lock);
        assert!(from_start.is_err(), "{from_start:?}");
        assert_eq!(walk, Ok((vec![v[0], v[2]], BTreeSet::new())));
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
        b.loopuse_mut(lu_id).unwrap().start = LoopuseStart::Vertexuse(Some(vu_face));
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

    #[test]
    fn has_lamina_edge_matches_face_edges_scan() {
        use crate::curve::curve::Curve;
        use crate::math::Point3;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_primitives::create_box;
        use crate::primitive::api_trim_ops::create_planar_faces;

        let mut k = Kernel::default();
        // Closed manifold box: no face has a lamina edge.
        let closed = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        for &f in closed.face_list() {
            assert!(!has_lamina_edge(&closed, f).unwrap());
        }

        // Open planar plate with multiple holes: all edges are lamina.
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<Curve> {
            let pts = [
                Point3::new(x0, y0, 0.0),
                Point3::new(x1, y0, 0.0),
                Point3::new(x1, y1, 0.0),
                Point3::new(x0, y1, 0.0),
                Point3::new(x0, y0, 0.0),
            ];
            pts.windows(2)
                .map(|w| Curve::from(create_line_segment(w[0], w[1]).unwrap()))
                .collect()
        };
        let mut curves = rect(0.0, 0.0, 30.0, 30.0);
        curves.extend(rect(2.0, 2.0, 6.0, 6.0));
        curves.extend(rect(10.0, 2.0, 14.0, 6.0));
        curves.extend(rect(20.0, 2.0, 24.0, 6.0));
        let open = create_planar_faces(&mut k, &curves).unwrap();
        let f = open.face_list()[0];
        assert!(has_lamina_edge(&open, f).unwrap());

        // Dangling face id returns NotFound, matching face_edges.
        assert!(has_lamina_edge(&open, FaceId::from_index(u32::MAX)).is_err());
    }

    #[test]
    fn marks_sparse_to_dense_promotion_preserves_records_and_high_indices() {
        let mut k = Kernel::default();
        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();
        lock.new_mark(std::slice::from_mut(&mut k.context)).unwrap();
        let mark = lock.mark_type();

        let mut marks = Marks::default();
        // Sparse path with high arena index stays in Sparse storage without allocating a dense table.
        let high = Entity::Vertexuse(VertexuseId::from_index(50_000));
        marks.mark(&k, high, mark);
        assert!(matches!(marks.0[4], MarkTable::Sparse { .. }));
        assert!(marks.is_marked(&k, high, mark));
        assert!(!marks.is_marked(&k, Entity::Vertexuse(VertexuseId::from_index(49_999)), mark));

        // Insert a custom record and more than MARKS_SPARSE_LIMIT entries to trigger Dense promotion.
        let mut custom = Topology::default();
        custom.set_user_index1(42);
        marks.set_record(Entity::Vertex(VertexId::from_index(7)), custom);
        for i in 0..=(MARKS_SPARSE_LIMIT as u32 + 10) {
            marks.mark(&k, Entity::Vertex(VertexId::from_index(i)), mark);
        }
        assert!(matches!(marks.0[2], MarkTable::Dense(_)));
        assert_eq!(
            marks
                .record(Entity::Vertex(VertexId::from_index(7)))
                .map(Topology::user_index1),
            Some(42)
        );
        for i in 0..=(MARKS_SPARSE_LIMIT as u32 + 10) {
            assert!(marks.is_marked(&k, Entity::Vertex(VertexId::from_index(i)), mark));
        }
        assert!(!marks.is_marked(
            &k,
            Entity::Vertex(VertexId::from_index(MARKS_SPARSE_LIMIT as u32 + 99)),
            mark
        ));
    }

    #[test]
    fn shell_traversal_to_vertices_defers_unrelated_loops_and_falls_back_across_face() {
        use crate::curve::curve::Curve;
        use crate::math::Point3;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;

        let mut k = Kernel::default();
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<Curve> {
            let pts = [
                Point3::new(x0, y0, 0.0),
                Point3::new(x1, y0, 0.0),
                Point3::new(x1, y1, 0.0),
                Point3::new(x0, y1, 0.0),
                Point3::new(x0, y0, 0.0),
            ];
            pts.windows(2)
                .map(|w| Curve::from(create_line_segment(w[0], w[1]).unwrap()))
                .collect()
        };
        let mut curves = rect(0.0, 0.0, 100.0, 100.0);
        for i in 0..12 {
            let x0 = 2.0 + f64::from(i) * 7.0;
            curves.extend(rect(x0, 10.0, x0 + 4.0, 14.0));
        }
        let b = create_planar_faces(&mut k, &curves).unwrap();
        let f = b.face_list()[0];
        let fu = b.face(f).unwrap().faceuse.unwrap();
        let shell = b.faceuse(fu).unwrap().shell.unwrap();
        let loopuses = b.faceuse(fu).unwrap().loopuses.clone();
        assert_eq!(loopuses.len(), 13);

        let loop_verts = |lu: LoopuseId| -> Vec<VertexId> {
            face::loopuse_vertexuses(&b, lu)
                .unwrap()
                .into_iter()
                .map(|vu| b.vertexuse(vu.unwrap()).unwrap().vertex.unwrap())
                .collect()
        };
        let hole0_verts = loop_verts(loopuses[1]);
        let hole5_verts = loop_verts(loopuses[6]);
        let start = hole0_verts[0];

        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            crate::geom::context::ALL_MARKS,
        )
        .unwrap();

        // Case 1: asked vertices all live on hole0 -> exits without expanding unrelated loops,
        // so Marks::Vertexuse stays in compact Sparse storage (<< 52 total face vertexuses).
        let mut marks = Marks::default();
        let mut asked: BTreeSet<VertexId> = hole0_verts.iter().copied().collect();
        shell_traversal_to_vertices(&mut k, &b, &mut marks, start, shell, &mut asked, &lock)
            .unwrap();
        assert!(asked.is_empty());
        for &v in &hole0_verts {
            assert!(marks.is_marked(&k, Entity::Vertex(v), lock.mark_type()));
        }
        assert!(
            matches!(marks.0[4], MarkTable::Sparse { .. }),
            "local loop walk must stay sparse and avoid scanning unrelated hole loops"
        );
        assert!(
            !marks.is_marked(&k, Entity::Vertex(hole5_verts[0]), lock.mark_type()),
            "unrelated hole loop should not be visited when local loop satisfies asked"
        );

        // Case 2: asked includes a vertex on a different loop of the same face -> deferred_faces
        // expands the remaining loops and reaches it.
        let mut marks2 = Marks::default();
        let mut asked2: BTreeSet<VertexId> = BTreeSet::from([start, hole5_verts[0]]);
        shell_traversal_to_vertices(&mut k, &b, &mut marks2, start, shell, &mut asked2, &lock)
            .unwrap();
        assert!(asked2.is_empty());
        assert!(marks2.is_marked(&k, Entity::Vertex(hole5_verts[0]), lock.mark_type()));

        // Case 3: unreachable stray vertex exhausts the full shell and leaves only stray.
        let mut marks3 = Marks::default();
        let stray = VertexId::from_index(u32::MAX);
        let mut asked3: BTreeSet<VertexId> = BTreeSet::from([start, stray]);
        shell_traversal_to_vertices(&mut k, &b, &mut marks3, start, shell, &mut asked3, &lock)
            .unwrap();
        assert_eq!(asked3, BTreeSet::from([stray]));
        for &v in &hole5_verts {
            assert!(marks3.is_marked(&k, Entity::Vertex(v), lock.mark_type()));
        }
    }

    #[test]
    fn certified_planar_is_inner_shell_matches_rays_on_box_holed_box_and_far_origin() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        // 1. Standard box: outer (infinite region) shell -> false, solid shell -> true.
        let mut box_b = create_box(&mut k, Vec3::ZERO, 10.0, 20.0, 30.0).unwrap();
        let shells = crate::topology::brep::p1::shells(&mut k, &box_b, None).unwrap();
        assert_eq!(shells.len(), 2);
        let mut results = Vec::new();
        for s in shells {
            let fus = box_b.shell(s).unwrap().get_faceuses().unwrap();
            let fast = certified_planar_is_inner_shell(&k, &box_b, &fus).unwrap();
            let rays = is_inner_shell_rays(&mut k, &mut box_b, &fus).unwrap();
            assert_eq!(fast, Some(rays));
            results.push(rays);
        }
        results.sort_unstable();
        assert_eq!(results, vec![false, true]);

        // 2. Box with through-hole (multi-loop planar top/bottom faces): both shells certified.
        let outer = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let cutter = create_box(&mut k, Vec3::new(3.0, 3.0, -2.0), 4.0, 4.0, 14.0).unwrap();
        let mut holed = boolean_difference(&mut k, outer, cutter).unwrap();
        let holed_shells = crate::topology::brep::p1::shells(&mut k, &holed, None).unwrap();
        assert_eq!(holed_shells.len(), 2);
        let mut holed_res = Vec::new();
        for s in holed_shells {
            let fus = holed.shell(s).unwrap().get_faceuses().unwrap();
            let fast = certified_planar_is_inner_shell(&k, &holed, &fus).unwrap();
            let rays = is_inner_shell_rays(&mut k, &mut holed, &fus).unwrap();
            assert_eq!(fast, Some(rays));
            holed_res.push(rays);
        }
        holed_res.sort_unstable();
        assert_eq!(holed_res, vec![false, true]);

        // 3. Hollow box with interior void cavity (4 shells: 2 outer, 2 inner cavity).
        let outer2 = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let cavity = create_box(&mut k, Vec3::new(2.0, 2.0, 2.0), 6.0, 6.0, 6.0).unwrap();
        let mut hollow = boolean_difference(&mut k, outer2, cavity).unwrap();
        let hollow_shells = crate::topology::brep::p1::shells(&mut k, &hollow, None).unwrap();
        assert_eq!(hollow_shells.len(), 4);
        let mut hollow_res = Vec::new();
        for s in hollow_shells {
            let fus = hollow.shell(s).unwrap().get_faceuses().unwrap();
            let fast = certified_planar_is_inner_shell(&k, &hollow, &fus).unwrap();
            let rays = is_inner_shell_rays(&mut k, &mut hollow, &fus).unwrap();
            assert_eq!(fast, Some(rays));
            hollow_res.push(rays);
        }
        hollow_res.sort_unstable();
        assert_eq!(hollow_res, vec![false, false, true, true]);

        // 4. Box shifted far from the origin: still cleanly certified without cancellation.
        let mut far = create_box(&mut k, Vec3::new(1.0e8, -2.0e8, 3.0e8), 2.0, 3.0, 4.0).unwrap();
        for s in crate::topology::brep::p1::shells(&mut k, &far, None).unwrap() {
            let fus = far.shell(s).unwrap().get_faceuses().unwrap();
            let fast = certified_planar_is_inner_shell(&k, &far, &fus).unwrap();
            let rays = is_inner_shell_rays(&mut k, &mut far, &fus).unwrap();
            assert_eq!(fast, Some(rays));
        }

        // 5. Cancellation is propagated from the planar-shell certificate.
        let cancel = crate::kernel::CancelToken::new();
        cancel.cancel();
        k.set_cancel_token(cancel);
        let fus0 = far
            .shell(crate::topology::brep::p1::shells(&mut k, &far, None).unwrap()[0])
            .unwrap()
            .get_faceuses()
            .unwrap();
        assert!(matches!(
            is_inner_shell(&mut k, &mut far, &fus0),
            Err(SolidError::Cancelled { .. })
        ));
    }

    #[test]
    fn certified_planar_is_inner_shell_falls_back_on_non_planar_open_thin_and_disconnected() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        use crate::primitive::api_trim_ops::create_planar_faces;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let shells = crate::topology::brep::p1::shells(&mut k, &b, None).unwrap();
        let s0_fus = b.shell(shells[0]).unwrap().get_faceuses().unwrap();
        let s1_fus = b.shell(shells[1]).unwrap().get_faceuses().unwrap();

        // Open shell (missing one faceuse) must fall back.
        assert_eq!(
            certified_planar_is_inner_shell(&k, &b, &s0_fus[..5]).unwrap(),
            None
        );

        // Duplicate faceuse must fall back.
        let mut dup = s0_fus.clone();
        dup.push(s0_fus[0]);
        assert_eq!(certified_planar_is_inner_shell(&k, &b, &dup).unwrap(), None);

        // Disconnected two-shell union (outward + inward) must fall back so volumes can't cancel.
        let mut both = s0_fus.clone();
        both.extend_from_slice(&s1_fus);
        assert_eq!(
            certified_planar_is_inner_shell(&k, &b, &both).unwrap(),
            None
        );

        // Curved shell (cylinder) must fall back.
        let cyl = create_cylinder(&mut k, Vec3::ZERO, 5.0, 10.0).unwrap();
        for s in crate::topology::brep::p1::shells(&mut k, &cyl, None).unwrap() {
            let fus = cyl.shell(s).unwrap().get_faceuses().unwrap();
            assert_eq!(
                certified_planar_is_inner_shell(&k, &cyl, &fus).unwrap(),
                None
            );
        }

        // Paper-thin box smaller than vertex/face/edge tolerances must fall back.
        let thin = create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 1.0e-7).unwrap();
        for s in crate::topology::brep::p1::shells(&mut k, &thin, None).unwrap() {
            let fus = thin.shell(s).unwrap().get_faceuses().unwrap();
            assert_eq!(
                certified_planar_is_inner_shell(&k, &thin, &fus).unwrap(),
                None
            );
        }

        // Inverted faceuse orientation (negative 2D loop area) must fall back.
        let orig_orient = b.faceuse(s0_fus[0]).unwrap().orientation;
        b.faceuse_mut(s0_fus[0]).unwrap().orientation = match orig_orient {
            OrientType::Same => OrientType::Opposite,
            _ => OrientType::Same,
        };
        assert_eq!(
            certified_planar_is_inner_shell(&k, &b, &s0_fus).unwrap(),
            None
        );
        b.faceuse_mut(s0_fus[0]).unwrap().orientation = orig_orient;

        // Multi-segment degree-1 non-rational B-spline edge: off-plane bend must fall back,
        // while a collinear/in-plane multi-segment polyline is summed segment-by-segment.
        let e0 = b.edge_list()[0];
        let v_a = b.edge(e0).unwrap().vertices[0];
        let v_b = b.edge(e0).unwrap().vertices[1];
        let pa = b.vertex(v_a).unwrap().point;
        let pb = b.vertex(v_b).unwrap().point;
        let mid = (pa + pb) * 0.5;
        let off_plane = mid + Vec3::new(0.5, 0.5, 0.5);
        let mk_poly = |m: Vec3| {
            let cpts = vec![
                CPoint::new(pa.x, pa.y, pa.z, NOW),
                CPoint::new(m.x, m.y, m.z, NOW),
                CPoint::new(pb.x, pb.y, pb.z, NOW),
            ];
            let nl = NlCurve::new(cpts, 1, vec![0.0, 0.0, 0.5, 1.0, 1.0]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 3, false))
        };
        b.edge_mut(e0).unwrap().curve = Some(mk_poly(off_plane));
        b.edge_mut(e0).unwrap().interval = crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0);
        assert_eq!(
            certified_planar_is_inner_shell(&k, &b, &s0_fus).unwrap(),
            None
        );

        b.edge_mut(e0).unwrap().curve = Some(mk_poly(mid));
        assert!(certified_planar_is_inner_shell(&k, &b, &s0_fus)
            .unwrap()
            .is_some());

        // has_lamina_edge must still report a missing edge link on loop 0 even when the last
        // loop has a lamina edge.
        let mut sheet_curves = Vec::new();
        for pts in [
            [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(20.0, 20.0, 0.0),
                Vec3::new(0.0, 20.0, 0.0),
                Vec3::new(0.0, 0.0, 0.0),
            ],
            [
                Vec3::new(5.0, 5.0, 0.0),
                Vec3::new(10.0, 5.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
                Vec3::new(5.0, 10.0, 0.0),
                Vec3::new(5.0, 5.0, 0.0),
            ],
        ] {
            for w in pts.windows(2) {
                sheet_curves.push(Curve::from(create_line_segment(w[0], w[1]).unwrap()));
            }
        }
        let mut sheet = create_planar_faces(&mut k, &sheet_curves).unwrap();
        let sheet_f = sheet.face_list()[0];
        assert!(has_lamina_edge(&sheet, sheet_f).unwrap());
        let up_fu = sheet.face(sheet_f).unwrap().faceuse.unwrap();
        let lu0 = sheet.faceuse(up_fu).unwrap().loopuses[0];
        let LoopuseStart::Edgeuse(Some(eu0)) = sheet.loopuse(lu0).unwrap().start else {
            panic!("expected edge loop");
        };
        sheet.edgeuse_mut(eu0).unwrap().edge = None;
        assert!(has_lamina_edge(&sheet, sheet_f).is_err());
    }

    #[test]
    fn mark_table_sparse_to_dense_promotion_preserves_marks() {
        let mut k = Kernel::default();
        let lock = MarkLock::new(
            std::slice::from_mut(&mut k.context),
            0,
            MarkType::Mark.code(),
        )
        .unwrap();
        let mt = lock.mark_type();
        let mut marks = Marks::default();
        let ids: Vec<FaceId> = (0..(MARKS_SPARSE_LIMIT + 25) as u32)
            .map(|i| FaceId::from_index(i * 3))
            .collect();

        // Populate up to sparse limit (including duplicate re-marks) without promoting.
        for &f in &ids[..MARKS_SPARSE_LIMIT] {
            assert!(!marks.is_marked(&k, Entity::Face(f), mt));
            marks.mark(&k, Entity::Face(f), mt);
            marks.mark(&k, Entity::Face(f), mt);
            assert!(marks.is_marked(&k, Entity::Face(f), mt));
        }
        assert!(matches!(marks.0[0], MarkTable::Sparse { .. }));

        // Next distinct insert triggers promotion to Dense and preserves all earlier marks.
        for &f in &ids[MARKS_SPARSE_LIMIT..] {
            assert!(!marks.is_marked(&k, Entity::Face(f), mt));
            marks.mark(&k, Entity::Face(f), mt);
            assert!(marks.is_marked(&k, Entity::Face(f), mt));
        }
        assert!(matches!(marks.0[0], MarkTable::Dense(_)));
        for &f in &ids {
            assert!(marks.is_marked(&k, Entity::Face(f), mt));
        }
        assert!(!marks.is_marked(&k, Entity::Face(FaceId::from_index(1)), mt));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
