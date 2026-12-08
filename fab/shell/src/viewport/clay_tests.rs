    use super::*;
    const ID: Frame = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

    fn base() -> Base {
        let shape = Arc::new(SdfShape {
            root: SdfNode::Box {
                size: [40., 40., 20.],
                radius: 0.,
            },
            min: [-20., -20., -10.],
            max: [20., 20., 10.],
            materials: vec![],
        });
        Base {
            object: "box".into(),
            key: shape.key(),
            shape,
            to_printer: ID,
            pitch: DEFAULT_PITCH_MM,
            albedo: [0.8, 0.6, 0.4],
            epoch: 1,
        }
    }

    fn send(w: &ClayWorker, draft: u64, dab: ClayDab, finish: bool) -> ClayChunkDelta {
        w.send(ClayCmd::ApplyDabs {
            object: "box".into(),
            epoch: 1,
            draft,
            dabs: vec![dab],
            finish,
        });
        w.output.recv().unwrap()
    }

    #[test]
    fn clay_worker_install_warm_bricks_feeds_dab_without_recomputing_base() {
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let (point, radius) = ([0., 0., 10.], 0.75);
        let reach = hover_reach(radius, DEFAULT_PITCH_MM);
        let (lo, hi) = (point.map(|x| x - reach), point.map(|x| x + reach));
        // The cursor's bricks as a bulk sampler hands them over.
        let root = underlying(&base.shape);
        let mut sampled = ClayIsland::new(DEFAULT_PITCH_MM);
        sampled.materialize_region(lo, hi, &|p| value(root, p));
        let coords = region_brick_coords(DEFAULT_PITCH_MM, lo, hi);
        let entries: Vec<ClayBrickEntry> = coords.iter().map(|&b| sampled.base_at_bake.get(b).unwrap().clone()).collect();
        let warm_after = |epoch: u64, pitch: f32| {
            w.send(ClayCmd::InstallWarmBricks { object: "box".into(), epoch, pitch, coords: coords.clone(), entries: entries.clone() });
            let (tx, rx) = mpsc::channel();
            w.send(ClayCmd::InspectWarm(tx));
            rx.recv().unwrap()
        };
        assert_eq!(warm_after(2, DEFAULT_PITCH_MM), 0, "bricks of another epoch are ignored");
        assert_eq!(warm_after(1, 0.4), 0, "bricks of another pitch are ignored");
        assert_eq!(warm_after(1, DEFAULT_PITCH_MM), coords.len(), "the matching install fills the hover cache");
        assert!(w.output.try_recv().is_err(), "an install must never publish a mesh");
        let d = send(&w, 0, ClayDab { op: ClayBrushOp::ClayAdd, a: point, b: point, radius, strength: 0.7, plane: None, color: None, finish: None }, false);
        assert!(!d.updated_chunks.is_empty(), "the dab over the warmed region publishes its chunks");
        // Every base brick the dab created is the installed allocation itself: none was sampled again.
        let SdfNode::Clay { island, .. } = d.live.sdf.shape.sculpt_root() else { panic!("the live field is clay") };
        let mut taken = 0;
        for (b, entry) in island.base_at_bake.iter() {
            let at = coords.iter().position(|&c| c == b).unwrap_or_else(|| panic!("brick {b:?} lies outside the warmed region"));
            match (entry, &entries[at]) {
                (ClayBrickEntry::Data(got), ClayBrickEntry::Data(installed)) => {
                    assert!(Arc::ptr_eq(got, installed), "brick {b:?} was sampled again");
                    taken += 1;
                }
                (got, installed) => assert_eq!(got, installed, "brick {b:?}"),
            }
        }
        assert!(taken > 0 && island.base_at_bake.len() > taken, "the dab took data and absent bricks from the cache ({taken} data of {})", island.base_at_bake.len());
        drop(w);
        thread.join().unwrap();
    }

    /// The hover-pop regression: a legacy sculpt's log replayed in bulk while the cursor hovers
    /// changes nothing drawn, and is the island the first dab builds on.
    #[test]
    fn clay_worker_keeps_a_legacy_gpu_replay_unpublished_until_the_first_dab_takes_it() {
        use fab_sdf_engine::clay_gpu::{materialize_raw_twin, replay_twin, ClayPreparedBase};
        // A legacy sculpt: 4 gestures of 24 dabs on the box's top, one coloured.
        let of = SdfNode::Box { size: [40., 40., 20.], radius: 0. };
        let mut log = Strokes::default();
        for (row, op) in [StrokeOp::ClayAdd, StrokeOp::Raise, StrokeOp::Smooth, StrokeOp::ClayCarve].into_iter().enumerate() {
            log.begin_styled(op, 0.75, 0.7, None, 0, None, (row == 0).then_some([40, 200]));
            log.extend(&(0..7).map(|i| [-1.5 + 0.5 * i as f64, -1.2 + 0.8 * row as f64, 10.]).collect::<Vec<_>>());
        }
        let shape = Arc::new(SdfShape { root: SdfNode::Sculpt { strokes: Arc::new(log.clone()), of: Box::new(of.clone()) }, min: [-20., -20., -10.], max: [20., 20., 10.], materials: vec![] });
        let base = Base { key: shape.key(), shape, ..base() };
        let (key, pitch) = (base.key, base.pitch);
        // The log replayed in bulk, as the GPU's twin replays it.
        let sample = |p: [f64; 3]| value(&of, p);
        let plan = ClayReplayPlan::from_strokes(pitch, &log, &sample);
        assert!(plan.dabs() >= GPU_REPLAY_DAB_THRESHOLD && plan.born_dab.iter().filter(|b| **b != u32::MAX).count() >= GPU_MATERIALIZE_THRESHOLD, "a log the viewport sends to the GPU");
        let prepared = ClayPreparedBase::compile(&of).unwrap();
        let raw = materialize_raw_twin(&prepared.program, &prepared.slots, &plan.coords, pitch, IDENTITY_RIGID.map(|r| r.map(|v| v as f32)));
        let replayed = replay_twin(&plan, &raw);
        // The replay's own base allocations: the island that holds them was not replayed here.
        let replay_bases: HashMap<Coord, Arc<makepad_csg_sdf::clay::ClayBrick>> = replayed.clone().into_install().0.into_iter().filter_map(|b| match b.base {
            ClayBrickEntry::Data(data) => Some((b.coord, data)),
            _ => None,
        }).collect();
        assert!(!replay_bases.is_empty());
        let install = |key: ShapeKey, pitch: f32| {
            let (bricks, sprayed) = replayed.clone().into_install();
            ClayCmd::InstallGpuReplay { object: "box".into(), key, pitch, bricks, sprayed }
        };
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        let settled = || {
            let (tx, rx) = mpsc::channel();
            w.send(ClayCmd::InspectWarm(tx));
            rx.recv().unwrap();
        };
        let far = [12., 12., 10.];
        let dab = ClayDab { op: ClayBrushOp::ClayAdd, a: far, b: far, radius: 0.75, strength: 0.7, plane: None, color: None, finish: None };
        // Whether the island a dab left holds the replay's base allocations (all, or none: the
        // worker's own replay of the log allocates its own).
        let from_replay = |d: &ClayChunkDelta| {
            let SdfNode::Clay { island, .. } = d.live.sdf.shape.sculpt_root() else { panic!("the live field is clay") };
            let shared = replay_bases.iter().filter(|(b, data)| matches!(island.base_at_bake.get(**b), Some(ClayBrickEntry::Data(got)) if Arc::ptr_eq(got, data))).count();
            assert!(shared == 0 || shared == replay_bases.len(), "{shared} of {} replay bricks", replay_bases.len());
            (shared != 0, island.clone())
        };

        // The cursor hovers: the base is synced and the replay comes in. Nothing is published.
        w.send(ClayCmd::SyncBase(base.clone()));
        w.send(install(key, pitch));
        settled();
        assert!(w.output.try_recv().is_err(), "a replay installed on hover alone must not publish a delta");
        // The cursor leaves and comes back (a new epoch): still nothing drawn, no second replay
        // needed, and the first dab builds on the kept replay without replaying the log here.
        w.send(ClayCmd::ClearPreview("box".into()));
        w.send(ClayCmd::SyncBase(Base { epoch: 2, ..base.clone() }));
        settled();
        assert!(w.output.try_recv().is_err(), "coming back to the part publishes nothing either");
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 2, draft: 0, dabs: vec![dab], finish: true });
        let d = w.output.recv().unwrap();
        assert!(d.updated_chunks.iter().any(|c| !c.indices.is_empty()), "the first dab publishes the clay: {} chunks", d.updated_chunks.len());
        let (taken, island) = from_replay(&d);
        assert!(taken, "the first dab's island is the kept replay, not a replay of the log on the worker");
        // Under the dab (far from the log's strokes) that island is the cold f64 replay's,
        // within the GPU's f32 units.
        let cold = ClayIsland::from_strokes(pitch, &log, &sample);
        assert!(island.bricks.len() > cold.bricks.len(), "the dab adds its bricks to the log's");
        assert_eq!((island.colors.len(), island.finishes.len()), (cold.colors.len(), cold.finishes.len()), "the log's painted bricks");
        assert!(island.finishes.len() > 0, "the coloured gesture's finish");
        let mut worst = 0;
        for (b, exact) in cold.bricks.iter() {
            let got = island.bricks.get(b).unwrap_or_else(|| panic!("brick {b:?} is missing"));
            for i in 0..512 {
                worst = worst.max((i32::from(got.voxel(i).unwrap()) - i32::from(exact.voxel(i).unwrap())).abs());
            }
        }
        assert!(worst <= 2, "the field is {worst} units from the cold replay");

        // A replay of another field or pitch is never taken, nor one that was forgotten: the
        // first dab then replays the log here, as it does without a GPU.
        for (case, cmd) in [("another field", install([7; 32], pitch)), ("another pitch", install(key, 0.4)), ("forgotten", ClayCmd::ForgetReplay("box".into()))] {
            w.send(ClayCmd::ClearPreview("box".into()));
            w.send(ClayCmd::ForgetReplay("box".into()));
            w.send(ClayCmd::SyncBase(Base { epoch: 3, ..base.clone() }));
            if case == "forgotten" {
                w.send(install(key, pitch));
            }
            w.send(cmd);
            settled();
            assert!(w.output.try_recv().is_err(), "{case}: nothing is published before a dab");
            w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 0, dabs: vec![dab], finish: true });
            assert!(!from_replay(&w.output.recv().unwrap()).0, "{case}: the worker replays the log itself");
        }
        drop(w);
        thread.join().unwrap();
    }

    #[test]
    fn clay_worker_hover_prewarm_and_incremental_dab_uploads_only_dirty_chunks() {
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let mut p = [0., 0., 10.];
        let r = 0.75;
        w.send(ClayCmd::HoverPrewarm {
            object: "box".into(),
            epoch: 1,
            point: p,
            radius: r,
        });
        let (tx, rx) = mpsc::channel();
        w.send(ClayCmd::InspectWarm(tx));
        assert!(rx.recv().unwrap() > 0, "hover must sample base bricks");
        assert!(w.output.try_recv().is_err(), "hover alone must never publish a mesh");
        let mut live_key = [0; 32];
        let mut log = Strokes::default();
        for (i, (op, clay_op)) in [
            (StrokeOp::ClayAdd, ClayBrushOp::ClayAdd),
            (StrokeOp::Smooth, ClayBrushOp::Smooth),
            (StrokeOp::Flatten, ClayBrushOp::Flatten),
        ]
        .into_iter()
        .enumerate()
        {
            let plane = (op == StrokeOp::Flatten).then_some(([0., 0., 10.], [0., 0., 1.]));
            log.begin_anchored(op, r, 0.7, plane, 0);
            for k in 0..10 {
                let a = p;
                p[0] += 0.125;
                log.extend(&[p]);
                let d = send(
                    &w,
                    i as u64,
                    ClayDab {
                        op: clay_op,
                        a,
                        b: p,
                        radius: r,
                        strength: 0.7,
                        plane: plane.map(|(o, n)| (o.map(f64::from), n.map(f64::from))),
                        color: None, finish: None,
                    },
                    k == 9,
                );
                live_key = d.live.sdf.key;
                assert!(d.dab_ms.is_finite() && d.active_bounds_mm.is_some());
                for c in &d.updated_chunks {
                    assert!(
                        (-1..=0).contains(&c.coord[0]) && (-1..=0).contains(&c.coord[1]) && (0..=1).contains(&c.coord[2]),
                        "unrelated chunk {:?}",
                        c.coord
                    );
                    for v in c.vertices.chunks_exact(12) {
                        let n2 = v[4..7].iter().map(|v| v * v).sum::<f32>();
                        assert!((n2 - 1.).abs() < 1e-4, "invalid surface normal");
                    }
                    assert!(c.indices.iter().all(|&j| (j as usize) < c.vertices.len() / 12));
                }
                if k == 0 && i == 0 {
                    assert!(
                        d.updated_chunks.iter().any(|c| !c.indices.is_empty()),
                        "first dab should publish surface triangles"
                    );
                }
            }
        }
        let cold = (*base.shape).clone().clay_sculpted(Arc::new(log), base.pitch);
        assert_eq!(live_key, cold.key(), "hover and the provisional first point must not change replay");
        drop(w);
        thread.join().unwrap();
    }

    #[test]
    fn clay_worker_500_dab_stress_p99_and_determinism() {
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let mut log = Strokes::default();
        let radius = 1.;
        log.begin(StrokeOp::ClayAdd, radius, 0.67);
        let mut times = Vec::new();
        let mut last = [-16., 3., 10.];
        let mut live_key = [0; 32];
        let mut previous_bricks = 0;
        for i in 0..500 {
            let p = [-16. + f64::from(i) / 16., 3., 10.];
            log.extend(&[p]);
            let delta = send(
                &w,
                1,
                ClayDab {
                    op: ClayBrushOp::ClayAdd,
                    a: last,
                    b: p,
                    radius,
                    strength: 0.67,
                    plane: None,
                    color: None, finish: None,
                },
                i == 499,
            );
            last = p;
            let SdfNode::Clay { island, .. } = delta.live.sdf.shape.sculpt_root() else {
                panic!("missing clay field")
            };
            let bricks = island.bricks.len();
            times.push((
                delta.dab_ms,
                delta.mesh_ms,
                i,
                bricks.saturating_sub(previous_bricks),
                delta.updated_chunks.len(),
            ));
            previous_bricks = bricks;
            live_key = delta.live.sdf.key;
        }
        drop(w);
        thread.join().unwrap();
        assert_eq!(
            live_key,
            (*base.shape).clone().clay_sculpted(Arc::new(log), base.pitch).key(),
            "incremental differs from cold chronological replay"
        );
        times.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (p99, mesh, point, created, chunks) = times[494];
        eprintln!("clay worker: 500 individual dabs, p99 {p99:.3} ms ({mesh:.3} ms meshing and packing, dab {point}, {created} new bricks, {chunks} chunks)");
        if !cfg!(debug_assertions) {
            assert!(p99 < 2., "release worker dab plus dirty-chunk mesh p99 {p99:.3} ms exceeds 2 ms");
        }
    }

    #[test]
    fn clay_worker_grab_and_surface_follow_match_cold_replay_and_pack_pbr_vertex() {
        use makepad_csg_sdf::clay::{composite_clay_finish, DEFAULT_METALLIC_U8, DEFAULT_ROUGHNESS_U8};
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let mut log = Strokes::default();
        let mut chunks: HashMap<Coord, ChunkUpdate> = HashMap::new();
        let mut live = None;
        let mut stream = |draft: u64, op: ClayBrushOp, radius: f64, finish: Option<[u8; 2]>, points: &[[f64; 3]]| {
            let mut last = points[0];
            for (k, &p) in points.iter().enumerate() {
                let dab = ClayDab { op, a: last, b: p, radius, strength: 1., plane: None, color: None, finish };
                let d = send(&w, draft, dab, k + 1 == points.len());
                last = p;
                for c in d.updated_chunks {
                    chunks.insert(c.coord, c);
                }
                live = Some(d.live);
            }
        };
        // A grab pulls the box's top up past one brush radius, dab by dab.
        let grab: Vec<[f64; 3]> = (0..=10).map(|k| [0., 0., 10. + 0.25 * f64::from(k)]).collect();
        log.begin(StrokeOp::Grab, 2., 1.);
        log.extend(&grab);
        stream(1, ClayBrushOp::Grab, 2., None, &grab);
        // A glossy metal layer traced back and forth three times over one arc of the flat top.
        let finish = [30, 220];
        let ks = (0..=12).chain((0..12).rev()).chain(1..=12);
        let follow: Vec<[f64; 3]> = ks.map(|k| [-3. + 0.5 * f64::from(k), 6., 10.]).collect();
        log.begin_styled(StrokeOp::SurfaceFollow, 1.5, 1., None, 0, None, Some(finish));
        log.extend(&follow);
        stream(2, ClayBrushOp::SurfaceFollow, 1.5, Some(finish), &follow);
        drop(stream);
        drop(w);
        thread.join().unwrap();
        let live = live.unwrap();
        let cold = (*base.shape).clone().clay_sculpted(Arc::new(log), base.pitch);
        assert_eq!(live.sdf.key, cold.key(), "the worker's grab and surface follow differ from the cold replay");
        let SdfNode::Clay { island, .. } = live.sdf.shape.sculpt_root() else { panic!("missing clay field") };
        let SdfNode::Clay { island: cold_island, .. } = cold.sculpt_root() else { panic!("missing cold clay field") };
        assert_eq!((island.finishes.signature(), island.bricks.signature()), (cold_island.finishes.signature(), cold_island.bricks.signature()));
        // Every packed vertex carries the finish the island bakes there, in slots 3 and 7.
        let (mut glossy, mut plain) = (0, 0);
        for c in chunks.values() {
            for v in c.vertices.chunks_exact(12) {
                let uv = composite_clay_finish(island.sample_finish([v[0], v[1], v[2]].map(f64::from)), [DEFAULT_ROUGHNESS_U8, DEFAULT_METALLIC_U8]);
                assert_eq!([v[3], v[7]].map(f32::to_bits), shown_finish(uv).map(f32::to_bits));
                let on_layer = (v[0].abs() < 2.5) && ((v[1] - 6.).abs() < 0.25) && v[2] > 10.35;
                if on_layer {
                    assert!(v[3] < 0.35 && v[7] > 0.6, "the layer's crown is glossy metal: {} {}", v[3], v[7]);
                    glossy += 1;
                } else if (v[0].abs() > 6. || v[1] < 3.) && v[2] > 9.9 && v[2] < 10.1 {
                    assert_eq!([v[3], v[7]], shown_finish([u16::from(DEFAULT_ROUGHNESS_U8) * 257, u16::from(DEFAULT_METALLIC_U8) * 257]));
                    plain += 1;
                }
            }
        }
        assert!(glossy > 10 && plain > 10, "{glossy} glossy and {plain} plain vertices");
    }

    #[test]
    fn clay_brick_cache_preserves_committed_surface_in_a_partially_edited_chunk() {
        let mut b = base();
        let mut log = Strokes::default();
        log.begin(StrokeOp::ClayAdd, 0.6, 1.);
        log.extend(&[[2., 2., 10.]]);
        b.shape = Arc::new((*b.shape).clone().clay_sculpted(Arc::new(log), b.pitch));
        b.key = b.shape.key();
        let mut work = Working::new(b);
        let mut dab = ClayDab {
            op: ClayBrushOp::ClayCarve,
            a: [9., 7., 10.],
            b: [9., 7., 10.],
            radius: 0.7,
            strength: 1.,
            plane: None,
            color: None, finish: None,
        };
        for finish in [false, true] {
            let mut dirty = BTreeSet::new();
            if finish {
                dab.b[0] += 0.75;
            }
            work.apply(1, &[dab], finish, &mut dirty, &mut BTreeSet::new());
            let d = work.publish(dirty, BTreeSet::new(), Instant::now());
            let chunk = d.updated_chunks.iter().find(|c| c.coord == [0; 3]).unwrap();
            for update in &d.updated_chunks {
                for bit in 0..512 {
                    let [x, y, z] = update.coord.map(|q| 8 * q);
                    let b = [x + bit % 8, y + bit / 8 % 8, z + bit / 64];
                    let occupied = (0..27).all(|i| {
                        work.island
                            .bricks
                            .get([b[0] + i % 3 - 1, b[1] + i / 3 % 3 - 1, b[2] + i / 9 - 1])
                            .is_some()
                    });
                    assert_eq!((update.mask[bit as usize / 16] >> (bit % 16)) & 1 != 0, occupied);
                }
            }
            let cold = work.island.mesh_chunk(chunk.coord, &|p| value(underlying(&work.base.shape), p));
            // The cache packs bricks in coordinate order. Compare indexed, wound triangles
            // by position and normal so iteration order cannot mask a missing resident surface.
            let index_triangles = |indices: &[u32], vertex: &dyn Fn(usize) -> [u32; 6]| {
                let mut tris: Vec<_> = indices
                    .chunks_exact(3)
                    .map(|t| [vertex(t[0] as usize), vertex(t[1] as usize), vertex(t[2] as usize)])
                    .collect();
                tris.sort_unstable();
                tris
            };
            let cached = index_triangles(&chunk.indices, &|i| {
                let v = &chunk.vertices[12 * i..];
                [v[0], v[1], v[2], v[4], v[5], v[6]].map(f32::to_bits)
            });
            let expected = index_triangles(&cold.indices, &|i| {
                let v = cold.vertices[i];
                let [x, y, z] = v.pos;
                let [a, b, c] = decode_oct_normal(v.oct_normal);
                [x, y, z, a, b, c].map(f32::to_bits)
            });
            assert!(!expected.is_empty());
            assert_eq!(cached, expected, "incremental upload disagrees with a cold 64-cell mesh");
        }
    }

    #[test]
    fn clay_spraypaint_recolors_cached_bricks_with_no_extraction() {
        let mut b = base();
        let mut log = Strokes::default();
        log.begin(StrokeOp::ClayAdd, 0.6, 1.);
        log.extend(&[[2., 2., 10.]]);
        b.shape = Arc::new((*b.shape).clone().clay_sculpted(Arc::new(log), b.pitch));
        b.key = b.shape.key();
        let albedo = b.albedo;
        let mut work = Working::new(b);
        let publish = |work: &mut Working, draft: u64, dab: ClayDab| {
            let (mut touched, mut recolored) = (BTreeSet::new(), BTreeSet::new());
            work.apply(draft, &[dab], true, &mut touched, &mut recolored);
            let sdf = touched.len();
            let d = work.publish(touched, recolored, Instant::now());
            (sdf, d.updated_chunks.into_iter().find(|c| c.coord == [0; 3]).expect("the blob's chunk"), d.live.sdf.key)
        };
        let colors = |c: &ChunkUpdate| c.vertices.chunks_exact(12).map(|v| [v[8], v[9], v[10]].map(f32::to_bits)).collect::<Vec<_>>();
        let geometry = |c: &ChunkUpdate| c.vertices.chunks_exact(12).map(|v| [v[0], v[1], v[2], v[4], v[5], v[6]].map(f32::to_bits)).collect::<Vec<_>>();
        let own = albedo.map(f32::to_bits);
        // Red clay on the committed blob: remeshed, its new surface baked red, the rest the part's own.
        let add = ClayDab { op: ClayBrushOp::ClayAdd, a: [2., 2., 10.4], b: [2., 2., 10.4], radius: 0.6, strength: 1., plane: None, color: Some([255, 0, 0, 255]), finish: None };
        let (sdf, added, added_key) = publish(&mut work, 1, add);
        let extracted = work.extractions;
        assert!(sdf > 0 && extracted > 0);
        let red = colors(&added).iter().filter(|c| **c == [1f32, 0., 0.].map(f32::to_bits)).count();
        let plain = colors(&added).iter().filter(|c| **c == own).count();
        assert!(red > 20 && plain > 20, "{red} red and {plain} unpainted vertices");
        // A green spray from above: no brick's field moves, no surface is extracted, and the
        // one chunk is packed again with the same vertices in new colours.
        let top = [2., 2., 11.];
        let spray = ClayDab { op: ClayBrushOp::Spraypaint, a: top, b: top, radius: 2., strength: 1., plane: Some((top, [0., 0., 1.])), color: Some([0, 255, 0, 255]), finish: None };
        let hash = work.island.content_hash;
        let (sdf, sprayed, sprayed_key) = publish(&mut work, 2, spray);
        assert_eq!((sdf, work.extractions, work.island.content_hash), (0, extracted, hash));
        assert_eq!(sprayed_key, added_key, "a colour-only dab keeps the live field's key");
        assert_eq!((geometry(&sprayed), &sprayed.indices, sprayed.mask), (geometry(&added), &added.indices, added.mask));
        let changed: Vec<_> = colors(&sprayed).into_iter().zip(colors(&added)).zip(geometry(&sprayed)).filter(|((now, was), _)| now != was).collect();
        assert!(changed.len() > 10, "{} vertices recoloured", changed.len());
        for (_, at) in &changed {
            assert!(f32::from_bits(at[2]) > 9.9, "the spray stayed on the surfaces that face it");
        }
        assert!(changed.iter().any(|((now, _), _)| f32::from_bits(now[1]) > 0.8 && f32::from_bits(now[0]) < 0.5), "the brush's centre is green");
        // Every packed colour is what the painted island bakes at that vertex now.
        let own_rgba = base_rgba(albedo);
        for (at, packed) in geometry(&sprayed).into_iter().zip(colors(&sprayed)) {
            let clay = work.island.sample_color([at[0], at[1], at[2]].map(|c| f64::from(f32::from_bits(c))));
            let rgba = makepad_csg_sdf::clay::composite_clay_color(clay, own_rgba);
            assert_eq!(packed, [0, 1, 2].map(|k| shown_color(rgba, own_rgba, albedo)[k].to_bits()));
        }
    }

    #[test]
    fn clay_layer_removes_emptied_chunks_and_preserves_untouched_chunks() {
        let mut b = base();
        let center = [6., 6., 6.];
        let ball = SdfNode::Capsule {
            a: center,
            b: center,
            radius: 0.65,
        };
        b.shape = Arc::new(SdfShape {
            root: ball,
            min: [5.35; 3],
            max: [6.65; 3],
            materials: vec![],
        });
        b.key = b.shape.key();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(b));
        let press = ClayDab {
            op: ClayBrushOp::ClayAdd,
            a: center,
            b: center,
            radius: 0.8,
            strength: 1.,
            plane: None,
            color: None, finish: None,
        };
        let added = send(&w, 1, press, true);
        let mut cache = HashMap::from([([1, 0, 0], 9)]);
        for c in added.updated_chunks {
            PartClayChunks::install(&mut cache, c.coord, c.indices.is_empty(), || 7);
        }
        assert_eq!(cache.get(&[0, 0, 0]), Some(&7), "the materialized surface must allocate its chunk");
        assert_eq!(
            PartClayChunks::install(&mut cache, [0, 0, 0], false, || panic!("replaced resident geometry")),
            Some(&7)
        );
        let carved = send(
            &w,
            2,
            ClayDab {
                op: ClayBrushOp::ClayCarve,
                radius: 1.75,
                ..press
            },
            true,
        );
        assert!(carved.updated_chunks.iter().any(|c| c.coord == [0, 0, 0] && c.indices.is_empty()));
        for c in carved.updated_chunks {
            assert_ne!(c.coord, [1, 0, 0], "the carving dab touched an unrelated chunk");
            PartClayChunks::install(&mut cache, c.coord, c.indices.is_empty(), || 8);
        }
        assert_eq!(cache, HashMap::from([([1, 0, 0], 9)]));
        drop(w);
        thread.join().unwrap();
    }
    fn box_mesh(half: [f64; 3]) -> TriMesh {
        let mut m = TriMesh::new();
        m.vertices = (0..8).map(|c| makepad_csg_math::Vec3d::new(if c & 1 == 0 { -half[0] } else { half[0] }, if c & 2 == 0 { -half[1] } else { half[1] }, if c & 4 == 0 { -half[2] } else { half[2] })).collect();
        // Each face's four corners, counter-clockwise seen from outside.
        for [a, b, c, d] in [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]] {
            m.triangles.extend([[a, b, c], [a, c, d]]);
        }
        m
    }

    /// `island` over the test box, its box grown to hold the island as a build's field is.
    fn clay_shape(island: ClayIsland, of: SdfNode) -> Arc<SdfShape> {
        let (mut min, mut max) = ([-20., -20., -10.], [20., 20., 10.]);
        if let Some((lo, hi)) = island.bounds {
            for k in 0..3 {
                min[k] = f64::min(min[k], lo[k]);
                max[k] = f64::max(max[k], hi[k]);
            }
        }
        Arc::new(SdfShape { root: SdfNode::Clay { island: Arc::new(island), of: Box::new(of) }, min, max, materials: vec![] })
    }

    /// The base with a red bump on its top face, the island anchored to that face.
    fn anchored_base() -> (Base, Strokes) {
        use makepad_csg_sdf::clay::{AnchorFace, AnchorFeature, AnchorRole, RigidPose};
        use makepad_csg_sdf::strokes::{StrokeAnchorRecord, Swatch};
        let mut b = base();
        let top = RigidPose { origin: [0., 0., 10.], ..RigidPose::IDENTITY };
        let record = StrokeAnchorRecord { feature: AnchorFeature { id: "box".into(), instance: 0 }, role: AnchorRole::Named(AnchorFace::Top), bake_pose: top };
        let mut log = Strokes::default();
        let red = log.slot_for(Swatch { rgb: [1., 0., 0.], filament: None });
        let anchor = log.register_anchor(record.clone());
        log.begin_colored(StrokeOp::ClayAdd, 2., 1., None, anchor, Some(red));
        log.extend(&[[0., 0., 10.], [1., 0.5, 10.]]);
        let root = b.shape.root.clone();
        let island = makepad_csg_sdf::clay_regen::bake_island(b.pitch, &log, Some((&record, top, AnchorStatus::Bound)), &|p| value(&root, p));
        b.shape = clay_shape(island, root);
        b.key = b.shape.key();
        (b, log)
    }

    #[test]
    fn clay_layer_tier1_transport_keeps_resident_chunks_and_conservative_mask() {
        use makepad_csg_sdf::clay::RigidPose;
        let (b, _) = anchored_base();
        let SdfNode::Clay { island, of } = b.shape.sculpt_root() else { panic!("no clay") };
        let (island, of) = (island.clone(), of.clone());
        let mut work = Working::new(b.clone());
        // The committed surface, resident: every chunk of the island extracted and installed.
        let all: BTreeSet<Coord> = island.bricks.iter().map(|(c, _)| c).collect();
        let seeded = work.publish(all, BTreeSet::new(), Instant::now());
        assert!(seeded.part_masks.is_none(), "an unmoved island's masks are its chunks' own");
        let mut part = PartClayChunks { key: b.key, epoch: b.epoch, pitch: b.pitch, scale: [1.; 3], ..Default::default() };
        part.pose(&island);
        let mut resident: HashMap<Coord, usize> = HashMap::new();
        for (n, c) in seeded.updated_chunks.into_iter().enumerate() {
            PartClayChunks::install(&mut resident, c.coord, c.indices.is_empty(), || n);
            if c.mask.iter().any(|&bits| bits != 0) {
                part.masks.insert(c.coord, c.mask);
            }
        }
        assert!(!resident.is_empty() && !part.masks.is_empty() && part.is_identity_transport);
        let (before, extracted) = (resident.clone(), work.extractions);

        // Tier 1: the face rose 3.3 mm, slid, and turned 30 degrees about its normal.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let next = RigidPose { origin: [2.9, -1.3, 13.3], u: [cos, sin, 0.], v: [-sin, cos, 0.], normal: [0., 0., 1.] };
        let mut moved = (*island).clone();
        moved.set_anchor_pose(next, AnchorStatus::Bound);
        let shape = clay_shape(moved.clone(), *of);
        let next_base = Base { key: shape.key(), shape, ..b.clone() };
        assert_ne!(next_base.key, b.key, "a moved island keys anew");
        // The layer's part: the new key and pose, every resident chunk as it was, nothing queued.
        assert!(part.is_transport_of(next_base.key, &moved) && part.transport(next_base.key, &moved));
        assert_eq!((part.key, part.from_canonical, part.to_canonical, part.is_identity_transport), (next_base.key, moved.from_canonical, moved.to_canonical, false));
        assert!(part.pending.is_empty() && part.shown_masks().is_empty() && part.mask_dirty, "the canonical masks are held back at the new pose");
        assert_eq!(resident, before);
        assert!(!part.transport(next_base.key, &moved), "the same field again is no move");
        let mut edited = moved.clone();
        edited.materialize_region([9.; 3], [9.5; 3], &|_| 1.);
        assert!(!part.is_transport_of([7; 32], &edited), "other bricks are no transport");
        // The worker's island: the same bricks and meshes, no extraction, one delta with the
        // part-frame masks and no chunk.
        assert!(work.transport(next_base.clone()));
        let delta = work.publish(BTreeSet::new(), BTreeSet::new(), Instant::now());
        assert_eq!((work.extractions, delta.updated_chunks.len(), delta.base_key, delta.live.sdf.key), (extracted, 0, next_base.key, next_base.key));
        assert_eq!(delta.active_bounds_mm.map(|(lo, hi)| (lo, hi)), moved.bounds.map(|(lo, hi)| (lo.map(|x| x as f32), hi.map(|x| x as f32))));
        let masks = delta.part_masks.expect("a moved island sends part-frame masks");
        // Conservative: each masked part brick's eight corners lie in canonical bricks that
        // are occupied with all their neighbours.
        let edge = 8. * f64::from(b.pitch);
        let interior = |p: [f64; 3]| {
            let c = apply_rigid(&moved.to_canonical, p).map(|v| (v / edge).floor() as i32);
            (0..27).all(|i| work.island.bricks.get([c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1]).is_some())
        };
        let mut masked = 0;
        for (chunk, bits) in &masks {
            for bit in 0..512i32 {
                if (bits[bit as usize / 16] >> (bit % 16)) & 1 == 0 {
                    continue;
                }
                masked += 1;
                let brick = [chunk[0] * 8 + bit % 8, chunk[1] * 8 + bit / 8 % 8, chunk[2] * 8 + bit / 64];
                for corner in 0..8 {
                    let p: [f64; 3] = std::array::from_fn(|k| f64::from(brick[k] + ((corner >> k) & 1)) * edge);
                    assert!(interior(p), "part brick {brick:?} is masked with a corner outside the clay's interior");
                }
            }
        }
        let canonical: u32 = part.masks.values().flatten().map(|bits| bits.count_ones()).sum();
        assert!(masked > 0 && masked <= canonical as i32, "{masked} part bricks masked of {canonical} canonical");
        // The moved clay draws through its pose: a canonical vertex lands on the moved face.
        let frame = mul_affine(ID, part.from_canonical);
        let inverse = mul_linear_inv(ID, part.to_canonical);
        let top = apply_rigid(&frame, [0., 0., 10.]);
        assert!((0..3).all(|k| (top[k] - next.origin[k]).abs() < 1e-12));
        let back = apply_rigid(&inverse, top);
        assert!((0..3).all(|k| (back[k] - [0., 0., 10.][k]).abs() < 1e-12));
        // A dab in the part's frame lands on the moved island, in its canonical bricks.
        let at = apply_rigid(&moved.from_canonical, [6., -5., 10.]);
        let dab = ClayDab { op: ClayBrushOp::ClayAdd, a: at, b: at, radius: 1., strength: 1., plane: None, color: None, finish: None };
        let (mut touched, mut recolored) = (BTreeSet::new(), BTreeSet::new());
        work.apply(1, &[dab], true, &mut touched, &mut recolored);
        let root = underlying(&next_base.shape);
        let part_field = |p: [f64; 3]| work.island.sample(p, &|q| value(root, q));
        let above = |p: [f64; 3]| [p[0], p[1], p[2] + 0.5];
        assert!(!touched.is_empty() && part_field(above(at)) < 0., "the dab raised the moved face where the brush was");
        assert!(work.island.sample_canonical([6., -5., 10.5], &|p| value(root, apply_rigid(&moved.from_canonical, p))) < 0., "in the canonical frame it is where the face was baked");
        let after = work.publish(touched, recolored, Instant::now());
        assert!(!after.updated_chunks.is_empty() && after.part_masks.is_some() && work.extractions > extracted);
    }

    #[test]
    fn clay_worker_tier3_atomic_revision_swap_and_epoch_cancel() {
        use makepad_csg_sdf::clay_regen::{bake_island, regenerate_tiers_1_2, RegenTier};
        // A bump on the top of a 20 mm high box; the box then grows 0.4 mm taller under it.
        let mut log = Strokes::default();
        log.begin(StrokeOp::ClayAdd, 1.5, 1.);
        log.extend(&[[0., 0., 10.], [1., 0., 10.]]);
        log.begin(StrokeOp::Smooth, 1.5, 1.);
        log.extend(&[[0.5, 0., 10.8]]);
        let low = box_mesh([20., 20., 10.]);
        let low_field = LocalBaseField::whole(&low);
        let baked = bake_island(DEFAULT_PITCH_MM, &log, None, &|p| low_field.signed_distance(p));
        let tall = Arc::new(box_mesh([20., 20., 10.4]));
        let tier2 = regenerate_tiers_1_2(&baked, None, &tall, None, AnchorStatus::Bound, &log);
        assert_eq!(tier2.tier, RegenTier::Tier2Transfer);
        let plan = tier2.tier3_plan.clone().expect("the strokes reach the raised top");
        let log = Arc::new(log);
        let of = SdfNode::Box { size: [40., 40., 20.8], radius: 0. };
        let tier2_base = |epoch: u64| {
            let shape = Arc::new(SdfShape { root: SdfNode::Clay { island: Arc::new(tier2.island.clone()), of: Box::new(of.clone()) }, min: [-20., -20., -10.4], max: [20., 20., 12.5], materials: vec![] });
            Base { object: "box".into(), key: shape.key(), shape, to_printer: ID, pitch: DEFAULT_PITCH_MM, albedo: [0.8, 0.6, 0.4], epoch }
        };
        let job = |epoch: u64, key: ShapeKey| ClayCmd::RegenTier3 { object: "box".into(), epoch, tier2_key: key, mesh: tall.clone(), strokes: log.clone(), plan: plan.clone() };
        // What the replay makes of it, computed here.
        let expected = {
            let mut work = Working::new(tier2_base(1));
            work.regen_tier3(&tall, &log, &plan, &|| false).expect("not cancelled");
            work.island
        };
        assert_ne!(expected.content_hash, tier2.island.content_hash, "the replay refines the transfer");

        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        let first = tier2_base(1);
        w.send_all([ClayCmd::SyncBase(first.clone()), job(1, first.key)]);
        // One coherent delta: the refined island, its chunks, the next revision.
        let d = w.output.recv().unwrap();
        assert_eq!((d.epoch, d.revision, d.base_key), (1, 1, first.key));
        let SdfNode::Clay { island: live, .. } = d.live.sdf.shape.sculpt_root() else { panic!("no clay") };
        assert_eq!((live.content_hash, live.colors.signature()), (expected.content_hash, expected.colors.signature()));
        assert!(!d.updated_chunks.is_empty() && d.part_masks.is_none());
        assert_eq!(d.tier3_sig, Some((expected.bricks.signature(), expected.colors.signature())), "the delta says it is the replay's island");
        for c in &d.updated_chunks {
            assert!(c.indices.iter().all(|&j| (j as usize) < c.vertices.len() / 12));
        }
        // The layer's rule for it: the same base and epoch, a newer revision.
        let mut part = PartClayChunks { key: first.key, epoch: 1, ..Default::default() };
        let takes = |p: &PartClayChunks, d: &ClayChunkDelta| p.key == d.base_key && p.epoch == d.epoch && p.revision < d.revision;
        assert!(takes(&part, &d));
        part.revision = d.revision;
        assert!(!takes(&part, &d), "a revision is installed once");
        // The committed field of that replay (another key, the same island where it was) is
        // then these chunks: taken as a move, nothing uploaded again. The transfer is not.
        part.pose(&tier2.island);
        assert!(!part.is_transport_of([7; 32], &expected), "before the delta the chunks show the transfer");
        (part.clay_sig, part.tier3_sent) = (d.tier3_sig, Some(first.key));
        assert!(!part.is_transport_of([7; 32], &expected), "nor before its replay landed");
        part.tier3_landed = true;
        assert!(part.is_transport_of([7; 32], &expected) && !part.is_transport_of(first.key, &expected) && !part.is_transport_of([7; 32], &tier2.island));
        assert!(part.transport([7; 32], &expected) && part.key == [7; 32] && part.chunks.is_empty() && part.pending.is_empty());
        part.key = first.key;
        // A replay for another field, or for an epoch the worker does not hold, does nothing.
        w.send_all([job(1, [9; 32]), job(5, first.key)]);
        // An epoch 2 replay with the epoch 3 base already waiting behind it: superseded, it
        // is cancelled at its first poll and nothing of it is published.
        let (second, third) = (tier2_base(2), tier2_base(3));
        w.send_all([ClayCmd::SyncBase(second.clone()), job(2, second.key), ClayCmd::SyncBase(third.clone())]);
        let dab = ClayDab { op: ClayBrushOp::ClayAdd, a: [8., 8., 10.4], b: [8., 8., 10.4], radius: 0.8, strength: 1., plane: None, color: None, finish: None };
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 1, dabs: vec![dab], finish: true });
        let next = w.output.recv().unwrap();
        assert_eq!((next.epoch, next.revision, next.base_key), (3, 1, third.key), "the first delta after is the new epoch's own");
        assert_eq!(next.tier3_sig, None, "a drawn stroke's island is no replay's");
        assert!(!takes(&part, &next), "and the layer's part of the old epoch never takes it");
        let SdfNode::Clay { island: live, .. } = next.live.sdf.shape.sculpt_root() else { panic!("no clay") };
        // The superseded replay left the epoch 3 island the transfer's own, with the dab on it.
        let far = makepad_csg_sdf::clay_regen::brick_of_point([0., 0., 10.4], DEFAULT_PITCH_MM);
        assert_eq!(live.bricks.get(far), tier2.island.bricks.get(far));
        assert!(w.output.try_recv().is_err(), "nothing else was published");
        // A replay does not run over a stroke being drawn.
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 2, dabs: vec![ClayDab { a: [9., 8., 10.4], b: [9., 8., 10.4], ..dab }], finish: false });
        let drawing = w.output.recv().unwrap();
        w.send(job(3, third.key));
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 2, dabs: vec![ClayDab { a: [9., 8., 10.4], b: [9.5, 8., 10.4], ..dab }], finish: true });
        let finished = w.output.recv().unwrap();
        assert_eq!((drawing.revision, finished.revision), (2, 3));
        let SdfNode::Clay { island: live, .. } = finished.live.sdf.shape.sculpt_root() else { panic!("no clay") };
        assert_eq!(live.bricks.get(far), tier2.island.bricks.get(far), "the open stroke kept the replay out");
        drop(w);
        thread.join().unwrap();
    }
