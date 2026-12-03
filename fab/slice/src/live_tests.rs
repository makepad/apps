    use super::*;
    use makepad_fab_gcode::record::flags;

    /// An event's layers as the records their paths make.
    fn records_of_layers(layers: &[(u32, LivePaths)]) -> Vec<(u32, Vec<MoveRecord>)> {
        layers.iter().map(|(i, p)| (*i, p.records())).collect()
    }

    /// A band whose pieces prove its slope only cell by cell: a flat ellipsoid deep inside a ball,
    /// which read over the whole band reaches down to its own centre, where its estimate has no
    /// bound, and which a cell near it cuts away under the ball's deeper values. The band is
    /// traced at the slope its cells prove. A far piece replaced by a wider one grows the
    /// shape's box and changes the whole shape's measured slope; the edit cannot reach the cells
    /// round the ellipsoid, so the edited field takes them from the field before unread, the
    /// band keeps its slope bits and its layers, and a fresh field reads the same cells.
    #[test]
    fn a_band_its_cells_prove_keeps_its_slope_when_a_far_replace_grows_the_shape() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let to = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let tree = |far: SdfNode| {
            let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of: vec![SdfNode::Sphere { radius: 10.0 }, SdfNode::Ellipsoid { radii: [1.5, 1.5, 0.3] }, SdfNode::Transform { at: [0.0, 0.0, 40.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(far) }] };
            let (min, max) = makepad_csg_sdf::node_bounds(&root).expect("bounded");
            PartField::new(Arc::new(SdfShape { root, min, max, materials: Vec::new() }), to)
        };
        let wider = || SdfNode::Ellipsoid { radii: [14.0, 14.0, 0.5] };
        let (a, b) = (tree(SdfNode::Sphere { radius: 2.0 }), tree(wider()));
        assert!(b.shape.min[0] < a.shape.min[0] - 3.0 && b.shape.max[1] > a.shape.max[1] + 3.0, "the replace grows the shape's box: {:?} {:?}", a.shape.min, b.shape.min);
        let (s, w) = a.shape.clearance_in(&([-14.0, -14.0, 0.0], [14.0, 14.0, 1.0])).at(1.0);
        assert!(w < s, "the whole band proves no circle of the reach: {s} at {w}");
        let band = a.layer_slope(0.5);
        assert!(band.1 == f64::INFINITY && band != a.slope(), "its cells prove its own slope: {band:?}, the whole shape's {:?}", a.slope());
        // the edit, as the live slicer takes it: the edited field's bands from the last field's
        let kept = b.prove_bands(Some(&a));
        let r = crate::sdf_diff::changed_layers(&a, &b, 1.0).expect("a bounded change");
        assert!(!r.iter().any(|&(lo, hi)| lo <= 9.0 && hi >= -9.0), "the ball's layers are kept: {r:?}");
        assert_eq!(b.layer_slope(0.5), band, "the band keeps its slope bits");
        assert!(a.slope() != b.slope(), "the replace changes the whole shape's slope: {:?}, {:?}", a.slope(), b.slope());
        // the cell of the world's grid holding the ellipsoid: taken unread, and a fresh field
        // proves the same slopes
        let cell = |f: &PartField| {
            let bands = f.bands();
            bands.cells[(0 - bands.first) as usize].at(0, 0).cloned().flatten().expect("the cell holds the ball's values")
        };
        assert!(kept > 0 && Arc::ptr_eq(&cell(&a), &cell(&b)), "the edit leaves the cell: {kept} cells taken");
        let fresh = tree(wider());
        assert!(fresh.layer_slope(0.5) == b.layer_slope(0.5), "a fresh field reads the same slope");
        assert!(cell(&b).quads.iter().any(|q| q.get().is_some()), "the cell holds the slopes the first band proved");
        for z in -12..12 {
            let z = z as f64 + 0.5;
            assert!(fresh.plane_slope(z).same(&b.plane_slope(z)), "the edited field's bands are a fresh field's at {z}: {:?}, {:?}", fresh.plane_slope(z), b.plane_slope(z));
        }
    }

    /// A cell's proof goes with the fields that read it. Through two edits in a row, and a replace
    /// that changes the tree's form, which reaches every cell or, with a part no box holds, tells
    /// nothing of where it reaches, a field keeps the proof of a cell whose cut tree stays the
    /// same; the proofs of the cells an edit changes go with the fields that hold them, with the
    /// pieces of the shape they cut.
    #[test]
    fn a_proof_goes_with_the_fields_that_hold_it() {
        use makepad_csg_sdf::{SdfKernel, SdfNode, SdfOp};
        let to = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let at = |x: f64, radius: f64| SdfNode::Transform { at: [x, 0.0, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Sphere { radius }) };
        let tree = |of: Vec<SdfNode>| {
            let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of };
            let (min, max) = makepad_csg_sdf::node_bounds(&root).expect("bounded");
            PartField::new(Arc::new(SdfShape { root, min, max, materials: Vec::new() }), to)
        };
        let cell = |f: &PartField, x: i64| {
            let bands = f.bands();
            bands.cells[(0 - bands.first) as usize].at(x, 0).cloned().flatten().expect("the cell holds the shape's values")
        };
        let a = tree(vec![at(0.0, 5.0), at(40.0, 2.0)]);
        let (near, far_a) = (cell(&a, 0), Arc::downgrade(&cell(&a, 2)));

        // a far edit
        let b = tree(vec![at(0.0, 5.0), at(40.0, 3.0)]);
        assert!(b.prove_bands(Some(&a)) > 0, "the edit leaves cells");
        assert!(Arc::ptr_eq(&near, &cell(&b, 0)), "an edit leaves the far cell's proof");
        let far_b = Arc::downgrade(&cell(&b, 2));
        assert!(far_a.as_ptr() != far_b.as_ptr(), "the edit makes the cell it changes a proof of its own");
        drop(a);
        assert_eq!(far_a.strong_count(), 0, "the proof of what the edit changed goes with its field");

        // a replace: one more part changes the tree's form, so the change reaches every cell
        let c = tree(vec![at(0.0, 5.0), at(40.0, 3.0), at(-40.0, 2.0)]);
        assert_eq!(c.prove_bands(Some(&b)), 0, "no cell is left unread");
        assert!(Arc::ptr_eq(&near, &cell(&c, 0)), "a cell that cuts the same tree keeps its proof");
        assert!(far_b.as_ptr() == Arc::as_ptr(&cell(&c, 2)), "so does the far one");

        // and an edit right after it
        let d = tree(vec![at(0.0, 5.0), at(40.0, 4.0), at(-40.0, 2.0)]);
        d.prove_bands(Some(&c));
        assert!(Arc::ptr_eq(&near, &cell(&d, 0)), "two edits on, the same proof");
        assert!(far_b.as_ptr() != Arc::as_ptr(&cell(&d, 2)), "the edit changes the far cell");
        drop((b, c));
        assert_eq!(far_b.strong_count(), 0, "two edits on, the proof goes with the fields that held it");

        let last = Arc::downgrade(&near);
        drop((d, near));
        assert_eq!(last.strong_count(), 0, "with no field left, no proof stays");

        // with a part no box holds, a replace tells nothing of where it reaches
        let with_kernel = |extra: Option<SdfNode>| {
            let kernel = SdfNode::Kernel(SdfKernel { key: 0x5907, field: Arc::new(Spot { at: [0.0, 0.0, 3.0] }), splash: None, bounds: None, solid: None });
            let mut of = vec![at(0.0, 5.0), kernel];
            of.extend(extra);
            let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of };
            PartField::new(Arc::new(SdfShape { root, min: [-20.0, -6.0, -2.0], max: [20.0, 6.0, 2.0], materials: Vec::new() }), to)
        };
        let (e, f) = (with_kernel(None), with_kernel(Some(at(-16.0, 1.0))));
        assert!(makepad_csg_sdf::changed_within(&e.shape.root, e.window(), &f.shape.root, f.window()).is_none(), "the replace tells nothing of where it reaches");
        let kept = cell(&e, 0);
        assert_eq!(f.prove_bands(Some(&e)), 0, "no cell is left unread");
        assert!(Arc::ptr_eq(&kept, &cell(&f, 0)), "a cell that cuts the same tree keeps its proof all the same");
    }

    /// A field ten times as steep as a distance within half a millimetre of its small ball, and
    /// a distance elsewhere: a kernel no tree proves the slope of.
    struct Spot {
        at: [f64; 3],
    }

    impl makepad_csg_sdf::Sdf3 for Spot {
        fn distance(&self, p: Vec3d) -> f64 {
            let d = ((p.x - self.at[0]).powi(2) + (p.y - self.at[1]).powi(2) + (p.z - self.at[2]).powi(2)).sqrt() - 0.3;
            (10.0 * d).min(d + 1.8)
        }
    }

    /// The whole shape's measure, on a lattice over its box, steps over a small steep spot no
    /// tree proves, and a plane traced at that slope steps over the spot's crossing: its coarse
    /// cell's corners clear it. The spot's leaf of the world's grid proves no slope, so no circle
    /// that meets it is cleared, and the plane traced square by square finds the spot.
    #[test]
    fn a_steep_spot_the_whole_measure_steps_over_is_traced_where_no_leaf_proves_it() {
        use makepad_csg_sdf::{SdfKernel, SdfNode};
        let to = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        // at a coarse cell's centre, between the lattice points the whole shape is measured at
        let at = [0.5, 0.5, 0.0];
        let root = SdfNode::Kernel(SdfKernel { key: 0x5907, field: Arc::new(Spot { at }), splash: None, bounds: None, solid: None });
        let f = PartField::new(Arc::new(SdfShape { root, min: [-20.0, -20.0, -1.0], max: [20.0, 20.0, 1.0], materials: Vec::new() }), to);
        let near = |rs: &[ExPolygon]| rs.iter().flat_map(|r| r.rings()).flat_map(|r| r.pts.iter()).any(|q| (q.x_mm() - at[0]).hypot(q.y_mm() - at[1]) < 0.4);
        let whole = f.slope();
        assert!(whole.0 < 2.0 && whole.1 == f64::INFINITY, "the whole shape's measure steps over the spot: {whole:?}");
        let mut old = SdfSource::new(f.field().expect("a field"), (f.shape.min, f.shape.max));
        (old.params.lipschitz, old.params.window) = whole;
        assert!(!near(&old.contours(&[0.0])[0]), "the whole shape's slope steps over the spot");
        let plane = f.plane_slope(0.0);
        let map = plane.map.as_ref().expect("the band's map");
        assert!(map.most(at[0], at[1], 0.0).0 == f64::INFINITY, "the spot's leaf proves no slope: {plane:?}");
        assert!(near(&f.source().expect("a source").contours(&[0.0])[0]), "the plane traced square by square finds the spot");
    }
    use fab_plate::PartMesh;
    use makepad_fab_settings::profiles::Preset;
    use std::sync::mpsc;

    pub(super) fn cube(min: [f64; 3], size: [f64; 3]) -> PartMesh {
        let positions = (0..8u32).map(|i| [min[0] + size[0] * (i & 1) as f64, min[1] + size[1] * ((i >> 1) & 1) as f64, min[2] + size[2] * ((i >> 2) & 1) as f64]).collect();
        let triangles = vec![[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]];
        PartMesh { positions, triangles }
    }

    pub(super) fn setup() -> Arc<JobSetup> {
        let mut machine = Preset::default();
        machine.values.set_vec("nozzle_diameter", vec!["0.4".into(), "0.4".into()]);
        machine.values.set_vec("printable_area", fab_plate::machine::Machine::dual_nozzle_350().bed.corners());
        Arc::new(JobSetup {
            machine,
            process: Preset::default(),
            filaments: vec![Preset::default(), Preset::default()],
            filament_map: vec![1, 2],
            nozzle_volume_type: vec!["Standard".into(), "Standard".into()],
            bed_type: "Textured PEI Plate".into(),
            filament_map_mode: "Manual".into(),
            filament_colours: vec![None; 2],
        })
    }

    pub(super) fn plate() -> Plate {
        let part = |name: &str, filament: u32, mesh| Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: name.into(), name: name.into(), filament, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() };
        // A cap on a stem (bridges, overhangs) beside a box.
        let mut stem = cube([96.0, 96.0, 0.0], [8.0, 8.0, 8.0]);
        let cap = cube([88.0, 88.0, 8.0], [24.0, 24.0, 3.0]);
        let b = stem.positions.len() as u32;
        stem.positions.extend(cap.positions);
        stem.triangles.extend(cap.triangles.iter().map(|t| [t[0] + b, t[1] + b, t[2] + b]));
        Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("cap", 1, stem), part("box", 2, cube([200.0, 100.0, 0.0], [15.0, 12.0, 6.0]))] }
    }

    fn input(plate: &Plate) -> LiveInput {
        LiveInput::ready(1, 1, (*setup()).clone(), Arc::new(plate.clone()), Arc::new(Vec::new()))
    }

    #[test]
    fn overlap_binding_follows_the_unedited_whole_plate() {
        let input = input(&plate());
        let id = input.plate_id;
        let overlaps = Arc::new(fab_printability::overlaps(&input.plate, &|_| None, &|| false).unwrap());
        let edited = input.with_overlaps(Some(overlaps.clone()), id + 1);
        assert!(edited.known_overlaps().is_none(), "an input with a different plate id checks its own overlaps");
        let mut whole = edited.with_overlaps(Some(overlaps), id);
        assert!(whole.known_overlaps().is_some(), "the evaluated plate reuses its bound overlaps");
        whole.pieces = Some(Arc::new(crate::piece::Pieces { whole_plate: id, parts: Vec::new() }));
        assert!(whole.known_overlaps().is_none(), "a pieces input checks its own overlaps");
        whole.pieces = None;
        whole.place(0, affine_translate([1.0, 0.0, 0.0]));
        assert!(whole.known_overlaps().is_none(), "moving a part invalidates the plate allocation binding");
    }

    fn checkpoints() -> Next {
        let revision = Arc::new(AtomicU64::new(0));
        Arc::new(move || {
            let rev = revision.fetch_add(1, Ordering::AcqRel) + 1;
            let revision = revision.clone();
            Arc::new(move || revision.load(Ordering::Acquire) != rev)
        })
    }

    /// An engine on std threads with no trace host: every part is cut on the cores.
    pub(super) fn engine() -> (LiveEngine, mpsc::Receiver<LiveEvent>) {
        engine_seeing(|_| {})
    }

    /// [`engine`], whose sink shows each event to `see` first, on the thread that sent it.
    pub(super) fn engine_seeing(see: impl Fn(&LiveEvent) + Send + Sync + 'static) -> (LiveEngine, mpsc::Receiver<LiveEvent>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let spawn: Spawn = Arc::new(|_, job| {
            std::thread::spawn(job);
        });
        let sink: Sink = Arc::new(move |e| {
            see(&e);
            let _ = tx.lock().unwrap().send(e);
        });
        let engine = LiveEngine::new(spawn.clone(), sink, checkpoints());
        engine.set_resume(Arc::new(move |checkpoint| {
            let spawn = spawn.clone();
            Arc::new(move |urgency, job| {
                let checkpoint = checkpoint.clone();
                spawn(urgency, Box::new(move || { if urgency == Urgency::Viewed || !checkpoint() { job(); } }));
            })
        }));
        (engine, rx)
    }

    pub(super) fn settled(rx: &mpsc::Receiver<LiveEvent>, want: u64) -> Arc<Settled> {
        loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::Settled { tag, result, .. } if tag == want => return result.expect("sliced"),
                _ => {}
            }
        }
    }

    /// The engine's input calls answer while its sink is busy: thread A, whose new plate
    /// supersedes an open settle, is held inside the sink by that settle's answer, and thread B
    /// asks for the input's revision and moves a part meanwhile. A was in the sink holding the
    /// engine's state, so B waited for whatever the sink waited for (the app's locks).
    #[test]
    fn input_calls_answer_while_the_sink_holds_a_superseded_settle() {
        // Only a failure waits this long: on the pass path nothing waits on the clock.
        const STUCK: std::time::Duration = std::time::Duration::from_secs(5);
        let (arrived, at_sink) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        // No driver runs: the engine only takes inputs.
        let e = LiveEngine::new(Arc::new(|_, _| {}), Arc::new(move |event| {
            if let LiveEvent::Settled { result: Err(_), .. } = event {
                let _ = arrived.send(());
                let _ = wait.lock().unwrap().recv();
            }
        }), checkpoints());
        let i = input(&plate());
        e.settle(1, i.clone());
        let (plate_id, settings_id) = (i.plate_id + 1, i.settings_id);
        let a = {
            let e = LiveEngine { shared: e.shared.clone() };
            std::thread::spawn(move || e.set_input_with(plate_id, settings_id, 2, Arc::new(move || i.clone())))
        };
        at_sink.recv_timeout(STUCK).expect("the open settle is answered as superseded");
        let (answered, answer) = mpsc::channel();
        let b = LiveEngine { shared: e.shared.clone() };
        std::thread::spawn(move || {
            let revision = b.input_revision(plate_id, settings_id);
            b.set_transform(0, translate(1.0, 0.0));
            let _ = answered.send(revision);
        });
        let seen = answer.recv_timeout(STUCK).expect("an input call waits for the sink: the engine called it holding its state");
        drop(go);
        let revision = a.join().expect("the new plate is taken");
        assert_eq!(seen, Some(revision), "the input asked about is the new plate, taken before its sink call returned");
    }

    /// The engine's driver has exited, however many pool jobs its revisions took.
    fn idle(e: &LiveEngine) {
        e.wait_idle();
    }

    /// Runs `ui` (the UI's calls) on a thread of its own while another holds the engine's caches,
    /// as a worker does across all it does under them (a first call the JIT compiles included),
    /// and fails unless `ui` returns before they are let go.
    fn while_a_worker_holds_the_caches<T: Send + 'static>(e: &LiveEngine, ui: impl FnOnce(LiveEngine) -> T + Send + 'static) -> T {
        // Only a failure waits this long: on the pass path nothing waits on the clock.
        const STUCK: std::time::Duration = std::time::Duration::from_secs(5);
        let (held, is_held) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let worker = e.clone();
        let holder = std::thread::spawn(move || {
            let _caches = worker.shared.caches.lock().unwrap();
            held.send(()).unwrap();
            let _ = released.recv();
        });
        is_held.recv().unwrap();
        let (done, returned) = mpsc::channel();
        let on_ui = e.clone();
        std::thread::spawn(move || {
            let _ = done.send(ui(on_ui));
        });
        let out = returned.recv_timeout(STUCK);
        drop(release);
        holder.join().unwrap();
        out.expect("a UI call waits for the caches a worker holds")
    }

    fn translate(dx: f64, dy: f64) -> Affine {
        [[1.0, 0.0, 0.0, dx], [0.0, 1.0, 0.0, dy], [0.0, 0.0, 1.0, 0.0]]
    }

    /// The edge of a blade first breaks a layer as a sliver far narrower than a bead, and
    /// the blade widens too slowly for any overhang above it: a support has to reach that
    /// sliver all the same, or the print is refused, and the refusal must not come early,
    /// before the supports exist.
    #[test]
    fn a_floating_sliver_gets_a_support_that_reaches_it() {
        // Mid-air issues in the first report of the checks and in their last.
        let mid_air = |support: Option<&str>| -> (usize, usize) {
            let mut mesh = cube([110.0, 100.0, 0.0], [6.0, 6.0, 8.0]);
            let b = mesh.positions.len() as u32;
            // Its edge along y at z = 3.1 mm, 2.6 mm wide 4 mm higher up: 0.13 mm a layer.
            mesh.positions.extend([[100.0, 100.0, 3.1], [100.0, 103.0, 3.1], [98.7, 100.0, 7.1], [98.7, 103.0, 7.1], [101.3, 100.0, 7.1], [101.3, 103.0, 7.1]]);
            mesh.triangles.extend([[0, 4, 2], [1, 3, 5], [2, 4, 5], [2, 5, 3], [0, 2, 3], [0, 3, 1], [0, 1, 5], [0, 5, 4]].map(|t: [u32; 3]| t.map(|v| v + b)));
            let mut plate = plate();
            plate.parts.truncate(1);
            plate.parts[0].mesh = mesh;
            let mut job = (*setup()).clone();
            if let Some(kind) = support {
                job.process.values.set_str("enable_support", "1");
                job.process.values.set_str("support_type", kind);
                job.process.values.set_str("support_remove_small_overhang", "1");
            }
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(1, 1, job, Arc::new(plate), Arc::new(Vec::new())));
            let mut first = None;
            loop {
                if let LiveEvent::Issues { report, done, total, .. } = rx.recv().expect("the checks finish") {
                    let count = report.issues.iter().filter(|i| i.kind == "mid_air").count();
                    let first = *first.get_or_insert(count);
                    if done == total {
                        return (first, count);
                    }
                }
            }
        };
        assert_eq!(mid_air(None), (1, 1), "without supports the sliver floats");
        assert_eq!(mid_air(Some("tree(auto)")), (0, 0), "under a tree support");
        assert_eq!(mid_air(Some("normal(auto)")), (0, 0), "under a normal support");
    }

    /// The checks' report on a tree-supported part made of `boxes` (min, size; mm), with `settings`
    /// on top of the process's.
    fn boxes_report(boxes: &[([f64; 3], [f64; 3])], settings: &[(&str, &str)]) -> Arc<fab_printability::Report> {
        let mut mesh = PartMesh { positions: Vec::new(), triangles: Vec::new() };
        for &(min, size) in boxes {
            let c = cube(min, size);
            let b = mesh.positions.len() as u32;
            mesh.positions.extend(c.positions);
            mesh.triangles.extend(c.triangles.iter().map(|t| t.map(|v| v + b)));
        }
        let mut plate = plate();
        plate.parts.truncate(1);
        plate.parts[0].mesh = mesh;
        let mut job = (*setup()).clone();
        job.process.values.set_str("enable_support", "1");
        job.process.values.set_str("support_type", "tree(auto)");
        for &(k, v) in settings {
            job.process.values.set_str(k, v);
        }
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, job, Arc::new(plate), Arc::new(Vec::new())));
        loop {
            if let LiveEvent::Issues { report, done, total, .. } = rx.recv().expect("the checks finish") {
                if done == total {
                    return report;
                }
            }
        }
    }

    /// A revision tells how far it is on one bar, never going back: its supports are a stage of
    /// it, after the layers, named part by part with what each part's planner is at. Each
    /// part's supports go out as soon as it is planned, before the next part plans.
    #[test]
    fn supports_tell_their_progress_and_stream_part_by_part() {
        let plate = two_caps();
        let mut job = (*setup()).clone();
        job.process.values.set_str("enable_support", "1");
        job.process.values.set_str("support_type", "tree(auto)");
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, job, Arc::new(plate), Arc::new(Vec::new())));
        let (mut told, mut sent) = (Vec::new(), Vec::new());
        loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::Running { progress, stage, .. } => {
                    if let Some(words) = stage.strip_prefix("Supports: ") {
                        let second = words.starts_with("small cap (2 of 2)");
                        assert!(second || words.starts_with("cap (1 of 2)"), "the part by name and place: {words}");
                        assert_eq!(second, sent.len() == 1, "a part plans once the parts before it went out: {words}, sent {sent:?}");
                    }
                    told.push((progress, stage));
                }
                LiveEvent::PartSupports { part, done: true, .. } => sent.push(part),
                LiveEvent::Settled { tag: 1, result, .. } => {
                    result.expect("sliced");
                    break;
                }
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        idle(&e);
        assert_eq!(sent, [0, 1], "each part's supports, in turn");
        assert!(told.windows(2).all(|w| w[0].0 <= w[1].0), "never back: {told:?}");
        assert!(told.iter().all(|t| (0.0..=1.0).contains(&t.0)), "{told:?}");
        let stage = |t: &(f32, String)| STAGE_NAMES.iter().position(|n| t.1.starts_with(n)).expect("a stage's words");
        assert!(told.windows(2).all(|w| stage(&w[0]) <= stage(&w[1])), "the stages in order: {told:?}");
        // The supports are most of this slice: their stage moves the bar a long way, not at its end.
        let supports: Vec<f32> = told.iter().filter(|t| stage(t) == 1).map(|t| t.0).collect();
        let (first, last) = (supports.first().copied().unwrap_or(1.0), supports.last().copied().unwrap_or(0.0));
        assert!(first < 0.5 && last - first > 0.3, "the supports' share of the bar: {supports:?}");
    }

    /// A cup 20 mm square and 14 mm tall, its floor 1 mm and its walls 1.5 mm, with a shelf on one
    /// wall over the hollow, its underside at z 8.
    const CUP: [([f64; 3], [f64; 3]); 6] = [([100.0, 100.0, 0.0], [20.0, 20.0, 1.0]), ([100.0, 100.0, 0.0], [1.5, 20.0, 14.0]), ([118.5, 100.0, 0.0], [1.5, 20.0, 14.0]), ([100.0, 100.0, 0.0], [20.0, 1.5, 14.0]), ([100.0, 118.5, 0.0], [20.0, 1.5, 14.0]), ([101.5, 101.5, 8.0], [8.0, 17.0, 2.0])];

    /// What no support gets to inside a part is a warning saying how much and where, which lets
    /// Print go on: from the bed only, the cup's walls are in the way of what its shelf needs;
    /// allowed on the part, a support stands on the cup's floor and holds the shelf, and comes out
    /// through the open top.
    #[test]
    fn overhang_closed_in_from_the_bed_warns_and_is_held_on_the_part() {
        let from_bed = boxes_report(&CUP, &[("support_on_build_plate_only", "1")]);
        let warned = from_bed.issues.iter().find(|i| i.kind == "support_inside").unwrap_or_else(|| panic!("the shelf's underside is reported: {:?}", from_bed.issues.iter().map(|i| (i.kind, i.message.clone())).collect::<Vec<_>>()));
        assert_eq!(warned.severity, fab_printability::Severity::Warning);
        assert!(warned.area_mm2 > 100.0, "the shelf is 8 by 17 mm: {} mm2", warned.area_mm2);
        assert!((warned.highest_z - 8.0).abs() < 1.0 && (warned.at_mm[0] - 105.5).abs() < 5.0 && (warned.at_mm[1] - 110.0).abs() < 9.0, "under the shelf: {:?}", (warned.at_mm, warned.highest_z));
        assert_eq!(from_bed.counts()[0], 0, "Print goes on: {:?}", from_bed.issues.iter().map(|i| (i.kind, i.message.clone())).collect::<Vec<_>>());
        let on_part = boxes_report(&CUP, &[]);
        let left: Vec<(&str, String)> = on_part.issues.iter().filter(|i| i.kind.starts_with("support_") && i.highest_z > 6.0 && i.lowest_z < 10.0).map(|i| (i.kind, i.message.clone())).collect();
        assert!(left.is_empty(), "on the part the shelf is held, with nothing to tell: {left:?}");
    }

    /// The cup shut by a lid with a 1 mm hole in it: a cell whose window is narrower than the
    /// thinnest column. A support under its shelf and lid could not come out, so none stands there
    /// and that is a warning, with the window; asked to, the part's supports stand there and hold
    /// them, and the warning says they can't be removed.
    #[test]
    fn a_cell_with_a_narrow_window_keeps_its_supports_out_unless_asked() {
        let mut cell = CUP.to_vec();
        cell.extend([([101.5, 101.5, 12.0], [17.0, 8.0, 2.0]), ([101.5, 110.5, 12.0], [17.0, 8.0, 2.0]), ([101.5, 109.5, 12.0], [11.5, 1.0, 2.0]), ([114.0, 109.5, 12.0], [4.5, 1.0, 2.0])]);
        let kept_out = boxes_report(&cell, &[]);
        let told = |r: &fab_printability::Report| r.issues.iter().map(|i| (i.kind, i.message.clone())).collect::<Vec<_>>();
        let locked = kept_out.issues.iter().find(|i| i.kind == "support_locked").unwrap_or_else(|| panic!("what a support would be locked in under is told: {:?}", told(&kept_out)));
        assert_eq!(locked.severity, fab_printability::Severity::Warning);
        assert!(locked.message.contains("could not come out, window ") && locked.area_mm2 > 100.0, "{} ({} mm2)", locked.message, locked.area_mm2);
        assert!(!kept_out.issues.iter().any(|i| i.kind == "support_unremovable"), "{:?}", told(&kept_out));
        assert_eq!(kept_out.counts()[0], 0, "Print goes on: {:?}", told(&kept_out));
        let asked = boxes_report(&cell, &[("fab_support_inside", "1")]);
        assert!(!asked.issues.iter().any(|i| matches!(i.kind, "support_locked" | "support_inside")), "asked to, supports stand there: {:?}", told(&asked));
        let stuck = asked.issues.iter().find(|i| i.kind == "support_unremovable").unwrap_or_else(|| panic!("and say they can't be removed: {:?}", told(&asked)));
        assert!(stuck.message.contains("not removable through a ") && stuck.area_mm2 > 10.0, "{} ({} mm2)", stuck.message, stuck.area_mm2);
        assert_eq!(asked.counts()[0], 0, "Print goes on: {:?}", told(&asked));
    }

    #[test]
    fn a_spiral_layer_rises_by_its_path_z() {
        use makepad_fab_toolpath::{exp::mode, ExtrusionPath, Island, Role};
        let mut cfg = makepad_fab_settings::config::Config::new();
        cfg.set_str("filament_diameter", "1.75");
        let job = Job::new(cfg);
        // One revolution of a 10 mm square rising a 0.2 mm layer, and a flat infill line.
        let pts: Vec<Pt> = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]].iter().map(|p| Pt::from_mm(p[0], p[1])).collect();
        let spiral = ExtrusionPath { role: Role::OuterWall, pts, width: 0.45, height: 0.2, area: 0.09, speed: 50.0, z: vec![0.0, 0.05, 0.1, 0.15, 0.2], mode: mode::VASE, ..Default::default() };
        let flat = ExtrusionPath { role: Role::SparseInfill, pts: vec![Pt::from_mm(1.0, 1.0), Pt::from_mm(9.0, 1.0)], width: 0.45, height: 0.2, area: 0.09, speed: 50.0, ..Default::default() };
        let ol = ObjectLayer { islands: vec![Arc::new(Island { walls: vec![spiral], fills: vec![flat] })], ..Default::default() };
        let records = layer_records(3, 0.6, &ol, &job);
        assert_eq!(records.len(), 5);
        for (k, r) in records[..4].iter().enumerate() {
            assert!((r.p0[2] - (0.6 + 0.05 * k as f32)).abs() < 1e-5 && (r.p1[2] - (0.65 + 0.05 * k as f32)).abs() < 1e-5, "segment {k}: {:?} -> {:?}", r.p0, r.p1);
            assert_eq!((r.z_layer, r.mode, r.flags & flags::SLOPED), (0.6, mode::VASE, flags::SLOPED));
            // Timed and fed over the 3D length.
            assert!(((r.t_end - r.t_start) * 50.0 - 10.0f64.hypot(0.05)).abs() < 1e-6);
        }
        let line = &records[4];
        assert_eq!((line.p0[2], line.p1[2], line.mode, line.flags & flags::SLOPED), (0.6, 0.6, 0, 0));
    }

    #[test]
    fn panicking_part_job_fails_clears_progress_and_retries() {
        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(Mutex::new(None));
        let shown = progress.clone();
        let e = LiveEngine::new(Arc::new(|_, job| { std::thread::spawn(job); }), Arc::new(move |event| {
            match &event {
                LiveEvent::Progress { progress, .. } => *shown.lock().unwrap() = Some(*progress),
                LiveEvent::Settled { .. } => *shown.lock().unwrap() = None,
                _ => {}
            }
            let _ = tx.send(event);
        }), checkpoints());
        let plate = plate();
        *e.shared.panic_part.lock().unwrap() = Some(1);
        e.settle(1, input(&plate));
        let (mut failed, mut progressed, mut first_planned) = (false, false, false);
        loop {
            match rx.recv().expect("panic terminates the slice") {
                LiveEvent::Progress { .. } => progressed = true,
                LiveEvent::PartLayers { part: 0, .. } => first_planned = true,
                LiveEvent::Failed { revision, error } => {
                    assert_eq!(revision, 1);
                    assert_eq!(error, "injected part job panic");
                    assert!(!failed, "one failure event");
                    failed = true;
                }
                LiveEvent::Settled { tag, result, .. } => {
                    assert_eq!(tag, 1);
                    assert_eq!(result.err().as_deref(), Some("injected part job panic"));
                    break;
                }
                _ => {}
            }
        }
        idle(&e);
        assert!(failed && progressed && first_planned, "failure after progress and a streamed model layer");
        assert!(progress.lock().unwrap().is_none());
        {
            let state = e.shared.state.lock().unwrap();
            assert!(!state.running);
            assert!(state.settle.is_none());
            assert_eq!(state.served, state.revision);
            let caches = e.shared.caches.lock().unwrap();
            assert!(caches.meshes.is_empty() && caches.cuts.is_empty() && caches.plans.is_empty());
            assert!(caches.slot_fields.is_empty());
            assert!(caches.sent_cut.is_empty() && caches.sent_plan.is_empty());
            assert!(caches.toolpaths.is_none());
        }
        let planned = e.parts_planned();
        let traced = e.traced_count();
        // Same content and settings: a manual retry must not reuse partial
        // data or skip streams because of the failed job's sent markers.
        e.settle(2, input(&plate));
        let retry = settled(&rx, 2);
        idle(&e);
        assert!(progress.lock().unwrap().is_none());
        assert_eq!(e.parts_planned() - planned, 2);
        assert!(e.traced_count() > traced);
        assert_eq!(retry.gcode, crate::plate::slice_plate(&setup(), &plate).unwrap().gcode);
        assert!(!rx.try_iter().any(|event| matches!(event, LiveEvent::Failed { .. } | LiveEvent::Progress { .. })));
    }

    /// The print time asked for the moment the whole toolpaths are seen (the app asks then),
    /// while the engine still runs the checks that follow them, is answered: it was lost when
    /// the ask came before the revision was served.
    #[test]
    fn an_estimate_asked_as_the_toolpaths_arrive_is_answered() {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let shared: Arc<std::sync::OnceLock<std::sync::Weak<Shared>>> = Arc::new(std::sync::OnceLock::new());
        let me = shared.clone();
        let e = LiveEngine::new(Arc::new(|_, job| { std::thread::spawn(job); }), Arc::new(move |event| {
            if matches!(event, LiveEvent::Toolpaths { .. }) {
                if let Some(shared) = me.get().and_then(std::sync::Weak::upgrade) {
                    LiveEngine { shared }.estimate();
                }
            }
            let _ = tx.lock().unwrap().send(event);
        }), checkpoints());
        shared.set(Arc::downgrade(&e.shared)).ok();
        e.set_input(input(&plate()));
        loop {
            if let LiveEvent::Estimated { estimate, .. } = rx.recv().expect("the estimate asked as the toolpaths arrived") {
                assert!(estimate.stats.total_time > 0.0, "a print time");
                break;
            }
        }
    }

    #[test]
    fn a_slice_over_its_memory_fails_with_the_reason_and_the_next_one_runs() {
        let (e, rx) = engine();
        let over = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let says = over.clone();
        e.set_memory_guard(Arc::new(move || says.load(Ordering::Relaxed).then(|| "over the limit".to_string())));
        // The guard is asked every GUARD_MS, counted from the engine's start.
        std::thread::sleep(std::time::Duration::from_millis(GUARD_MS * 2));
        e.settle(1, input(&plate()));
        loop {
            match rx.recv().expect("an answer") {
                LiveEvent::Settled { tag: 1, result, .. } => {
                    assert_eq!(result.err().as_deref(), Some("over the limit"));
                    break;
                }
                _ => {}
            }
        }
        over.store(false, Ordering::Relaxed);
        e.settle(2, input(&plate()));
        settled(&rx, 2);
    }

    /// An idle or running slice fails with the caller's reason, answers an open settle, and
    /// the next slice sends every part again.
    #[test]
    fn a_failed_slice_fails_idle_or_running_and_the_next_sends_every_part() {
        let (e, rx) = engine();
        e.set_enabled(false);
        e.settle(1, input(&plate()));
        e.fail("lost".into());
        let mut failed = false;
        loop {
            match rx.recv().expect("an idle failure answers the open settle") {
                LiveEvent::Failed { error, .. } => {
                    assert_eq!(error, "lost", "an idle failure publishes the caller's reason");
                    failed = true;
                }
                LiveEvent::Settled { tag: 1, result, .. } => {
                    assert!(failed, "an idle failure publishes Failed before answering the open settle");
                    assert_eq!(result.err().as_deref(), Some("lost"), "an idle failure answers the open settle with the caller's reason");
                    break;
                }
                _ => {}
            }
        }
        e.set_enabled(true);

        e.set_input(input(&plate()));
        idle(&e);
        let parts: HashSet<_> = rx.try_iter().filter_map(|event| match event { LiveEvent::PartCut { part, .. } => Some(part), _ => None }).collect();
        let n = parts.len();
        assert!(n > 0, "a whole slice sends part cuts before its state is lost");
        e.fail("lost".into());
        assert!(matches!(rx.iter().find(|event| matches!(event, LiveEvent::Failed { .. })), Some(LiveEvent::Failed { error, .. }) if error == "lost"), "a failure after a whole slice publishes the caller's reason");
        e.set_input(input(&plate()));
        idle(&e);
        let events: Vec<_> = rx.try_iter().collect();
        let resent: HashSet<_> = events.iter().filter_map(|event| match event { LiveEvent::PartCut { part, .. } => Some(*part), _ => None }).collect();
        assert_eq!(resent, parts, "the same plate sends all {n} parts again after an idle failure");
        assert!(events.iter().any(|event| matches!(event, LiveEvent::Toolpaths { .. })), "the same plate sends toolpaths again after an idle failure");

        let other = LiveEngine { shared: e.shared.clone() };
        *e.shared.touched.lock().unwrap() = Some(Box::new(move || other.fail("lost".into())));
        e.settle(2, input(&plate()));
        let mut failed = false;
        loop {
            match rx.recv().expect("a running failure answers the open settle") {
                LiveEvent::Failed { error, .. } => {
                    assert_eq!(error, "lost", "a running failure publishes the caller's reason");
                    failed = true;
                }
                LiveEvent::Settled { tag: 2, result, .. } => {
                    assert!(failed, "a running failure publishes Failed before answering the open settle");
                    assert_eq!(result.err().as_deref(), Some("lost"), "a running failure answers the open settle with the caller's reason");
                    break;
                }
                _ => {}
            }
        }
        e.settle(3, input(&plate()));
        settled(&rx, 3);
        idle(&e);
        assert!(!e.shared.failing.load(Ordering::Relaxed), "a successful retry leaves no pending failure");
    }

    #[test]
    fn panicking_input_builder_waits_for_the_next_revision() {
        let (tx, rx) = mpsc::channel();
        let e = LiveEngine::new(Arc::new(|_, job| { std::thread::spawn(job); }), Arc::new(move |event| { let _ = tx.send(event); }), checkpoints());
        let attempts = Arc::new(AtomicU64::new(0));
        let calls = attempts.clone();
        e.settle_with(1, 1, 1, 2, Arc::new(move || {
            if calls.fetch_add(1, Ordering::Relaxed) == 0 { std::panic::panic_any(String::from("input job panic")); }
            input(&plate())
        }));
        idle(&e);
        assert_eq!(attempts.load(Ordering::Relaxed), 1);
        assert!(matches!(rx.iter().find(|e| !matches!(e, LiveEvent::Started { .. })), Some(LiveEvent::Failed { error, .. }) if error == "input job panic"));
        assert!(matches!(rx.recv().unwrap(), LiveEvent::Settled { result: Err(error), .. } if error == "input job panic"));
        assert!(!e.shared.state.lock().unwrap().running);
        assert!(e.shared.state.lock().unwrap().settle.is_none());
        e.release();
        idle(&e);
        assert_eq!(attempts.load(Ordering::Relaxed), 2);
        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|event| matches!(event, LiveEvent::Toolpaths { revision: 2, .. })));
        assert!(!events.iter().any(|event| matches!(event, LiveEvent::Failed { .. })));
    }

    /// A settled slice is the plain slice of the same plate, byte for byte,
    /// however many transforms and threads came before it.
    #[test]
    fn settled_equals_a_fresh_slice() {
        let plate = plate();
        let fresh = crate::plate::slice_plate(&setup(), &plate).unwrap();
        for threads in [1, 4] {
            par::set_threads(threads);
            let (e, rx) = engine();
            e.set_input(input(&plate));
            // A drag that is abandoned: newest wins, nothing queues.
            for k in 0..20 {
                e.set_transform(0, translate(k as f64, 0.5 * k as f64));
            }
            e.release();
            e.settle(7, input(&plate));
            let r = settled(&rx, 7);
            assert!(r.gcode == fresh.gcode, "threads {threads}: settled G-code differs from a fresh slice");
        }
        par::set_threads(1);
    }

    /// Random edit sequences (plates, transforms, releases, settles, at
    /// random moments while work runs): every settle answered for the newest
    /// plate is the fresh slice of that plate, byte for byte.
    #[test]
    fn random_edit_sequences_settle_exactly() {
        let base = plate();
        let variants: Vec<Plate> = (0..6)
            .map(|k| {
                let mut p = base.clone();
                p.parts[1].mesh.translate([k as f64 * 7.5, -(k as f64) * 3.25, 0.0]);
                if k % 2 == 1 {
                    // Taller box: other layers, other toolpaths.
                    for q in &mut p.parts[1].mesh.positions {
                        if q[2] > 1.0 {
                            q[2] += 2.0;
                        }
                    }
                }
                if k >= 4 {
                    // The cap's top face lifted: a local edit high on one part.
                    for q in &mut p.parts[0].mesh.positions {
                        if q[2] > 10.0 {
                            q[2] += 0.5 * (k - 3) as f64;
                        }
                    }
                }
                p
            })
            .collect();
        let fresh: Vec<String> = variants.iter().map(|p| crate::plate::slice_plate(&setup(), p).unwrap().gcode).collect();
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let inp = |k: usize| LiveInput::ready(10 + k as u64, 1, (*setup()).clone(), Arc::new(variants[k].clone()), Arc::new(Vec::new()));
        for round in 0..6 {
            par::set_threads([1, 4, 16][round % 3]);
            let (e, rx) = engine();
            let mut tag = 100 * round as u64;
            let mut current = 0usize;
            for _ in 0..(4 + rnd(10)) {
                match rnd(5) {
                    0 => {
                        current = rnd(variants.len() as u64) as usize;
                        e.set_input(inp(current));
                    }
                    1 => e.set_transform(rnd(2) as usize, translate(rnd(9) as f64 - 4.0, rnd(7) as f64 * 0.37)),
                    2 => e.release(),
                    3 => {
                        tag += 1;
                        current = rnd(variants.len() as u64) as usize;
                        e.settle(tag, inp(current));
                    }
                    _ => std::thread::sleep(std::time::Duration::from_millis(rnd(30))),
                }
            }
            tag += 1;
            e.settle(tag, inp(current));
            // Earlier settles may come back (or as superseded), sliced with the
            // transforms of their time: each is exactly the slice of what it reports.
            loop {
                match rx.recv().expect("settled") {
                    LiveEvent::Settled { tag: t, result, .. } if t == tag => {
                        let r = result.expect("sliced");
                        assert!(!r.transformed && r.gcode == fresh[current], "round {round}: settled G-code differs from a fresh slice of plate {current}");
                        break;
                    }
                    LiveEvent::Settled { result: Ok(r), .. } => {
                        let k = variants.iter().position(|v| v.parts.len() == r.sliced.len()).expect("a plate");
                        let again = slice_frames(&setup(), &variants[k], &r.sliced, &[], None).expect("the reported plate slices");
                        assert!(again.gcode == r.gcode, "round {round}: an earlier settle is not the slice of what it reports");
                    }
                    _ => {}
                }
            }
        }
        par::set_threads(1);
    }

    /// Parts given as frames: moving a part on the bed (live, then as a new
    /// plate with only its offset changed) plans nothing again, and the
    /// settled slice is the from-scratch slice of the moved plate.
    #[test]
    fn moved_parts_are_not_planned_again() {
        let base = plate();
        let frames_of = |dx: f64| -> Vec<Frame> {
            base.parts.iter().enumerate().map(|(i, p)| {
                let b = p.mesh.bounds();
                let c = [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0];
                let mut local = p.mesh.clone();
                local.translate([-c[0], -c[1], 0.0]);
                Frame { local: Arc::new(local), offset: [c[0] + if i == 1 { dx } else { 0.0 }, c[1], 0.0], field: None }
            }).collect()
        };
        let plate_of = |frames: &[Frame]| Plate {
            excluded: Vec::new(), settings: Vec::new(),
            parts: base.parts.iter().zip(frames).map(|(p, f)| {
                let mut m = (*f.local).clone();
                m.translate(f.offset);
                Part { mesh: m, ..p.clone() }
            }).collect(),
        };
        let (f0, f1) = (frames_of(0.0), frames_of(-40.25));
        // The moved frames share the parts' local meshes (as a re-evaluated model does).
        let f1: Vec<Frame> = f1.iter().zip(&f0).map(|(a, b)| Frame { local: b.local.clone(), offset: a.offset, field: None }).collect();
        let (p0, p1) = (plate_of(&f0), plate_of(&f1));
        let fresh1 = slice_frames(&setup(), &p1, &f1, &[], None).unwrap().gcode;
        let (e, rx) = engine();
        let input = |id: u64, p: &Plate, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        e.settle(1, input(1, &p0, &f0));
        let _ = settled(&rx, 1);
        let planned = e.parts_planned();
        assert_eq!(planned, 2);
        // The drag (live): contours only, translated.
        for k in 0..10 {
            e.set_transform(1, translate(-4.025 * k as f64, 0.0));
        }
        e.release();
        // The commit: the same parts, the box's offset changed.
        e.settle(2, input(2, &p1, &f1));
        let r = settled(&rx, 2);
        assert_eq!(e.parts_planned(), planned, "a moved part was planned again");
        assert!(r.gcode == fresh1, "the settled slice of the moved plate differs from slicing it from scratch");
    }

    /// An item printed into a part ([`makepad_fab_slicer::embed`]): the engine cuts it in the
    /// part's own frame, so a settle is the fresh slice of the plate with its pause, a host
    /// dragged and moved with its item plans nothing again, and a moved item cuts it again.
    #[test]
    fn an_embedded_item_rides_its_host_and_settles_to_a_fresh_slice() {
        let base = plate();
        let item = |dx: f64, dy: f64| fab_plate::ExcludedPart {
            part: Part { object: "item".into(), name: "Item".into(), mesh: cube([205.5 + dx, 104.0 + dy, 2.0], [4.0, 4.0, 2.0]), ..base.parts[1].clone() },
            link: None, frame: None, insert: Some(fab_plate::Insert { into: "box".into(), clearance: 0.2, embed: true, melt: None }),
            render: Default::default(), handles: Default::default(), model_to_plate: IDENTITY, paint: None,
        };
        let frames_of = |dx: f64| -> Vec<Frame> {
            base.parts.iter().enumerate().map(|(i, p)| {
                let b = p.mesh.bounds();
                let c = [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0];
                let mut local = p.mesh.clone();
                local.translate([-c[0], -c[1], 0.0]);
                Frame { local: Arc::new(local), offset: [c[0] + if i == 1 { dx } else { 0.0 }, c[1], 0.0], field: None }
            }).collect()
        };
        let plate_of = |frames: &[Frame], item: fab_plate::ExcludedPart| Plate {
            excluded: vec![item], settings: Vec::new(),
            parts: base.parts.iter().zip(frames).map(|(p, f)| {
                let mut m = (*f.local).clone();
                m.translate(f.offset);
                Part { mesh: m, ..p.clone() }
            }).collect(),
        };
        let (f0, f1) = (frames_of(0.0), frames_of(-40.25));
        let f1: Vec<Frame> = f1.iter().zip(&f0).map(|(a, b)| Frame { local: b.local.clone(), offset: a.offset, field: None }).collect();
        let (p0, p1) = (plate_of(&f0, item(0.0, 0.0)), plate_of(&f1, item(-40.25, 0.0)));
        let fresh1 = slice_frames(&setup(), &p1, &f1, &[], None).unwrap();
        assert_eq!(fresh1.gcode.matches("; FAB_PAUSE: ").count(), 1, "the fresh slice pauses for the item");
        let (e, rx) = engine();
        let input = |id: u64, p: &Plate, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p.printable()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        e.settle(1, input(1, &p0, &f0));
        let _ = settled(&rx, 1);
        let planned = e.parts_planned();
        for k in 0..10 {
            e.set_transform(1, translate(-4.025 * k as f64, 0.0));
        }
        e.release();
        e.settle(2, input(2, &p1, &f1));
        let r = settled(&rx, 2);
        assert_eq!(e.parts_planned(), planned, "a host moved with its item is not planned again");
        assert!(r.gcode == fresh1.gcode, "the settled slice of the moved plate differs from slicing it from scratch");
        let p2 = plate_of(&f1, item(-40.25, 1.5));
        e.settle(3, input(3, &p2, &f1));
        let r = settled(&rx, 3);
        assert_eq!(e.parts_planned(), planned + 1, "a moved item cuts its host again, and only it");
        assert!(r.gcode == slice_frames(&setup(), &p2, &f1, &[], None).unwrap().gcode && r.gcode != fresh1.gcode, "the moved item's cut is its fresh slice");
    }

    /// Parts given as frames whose colours are mapped anew (the same local meshes, the two
    /// parts' tools swapped): each plans with its new filament, and the settled slice is the
    /// from-scratch slice of the plate on its new tools.
    #[test]
    fn a_part_on_another_tool_plans_with_it() {
        let base = plate();
        let frames: Vec<Frame> = base.parts.iter().map(|p| {
            let b = p.mesh.bounds();
            let c = [(b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0];
            let mut local = p.mesh.clone();
            local.translate([-c[0], -c[1], 0.0]);
            Frame { local: Arc::new(local), offset: [c[0], c[1], 0.0], field: None }
        }).collect();
        let plate_on = |tools: [u32; 2]| Plate {
            excluded: Vec::new(), settings: Vec::new(),
            parts: base.parts.iter().zip(&frames).zip(tools).map(|((p, f), filament)| {
                let mut m = (*f.local).clone();
                m.translate(f.offset);
                Part { mesh: m, filament, ..p.clone() }
            }).collect(),
        };
        let (p0, p1) = (plate_on([1, 2]), plate_on([2, 1]));
        let fresh = slice_frames(&setup(), &p1, &frames, &[], None).unwrap();
        let (e, rx) = engine();
        let input = |id: u64, p: &Plate| {
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(frames.clone()));
            i
        };
        e.settle(1, input(1, &p0));
        let first = settled(&rx, 1);
        e.settle(2, input(2, &p1));
        let r = settled(&rx, 2);
        assert_ne!(first.stats.filament_mm, fresh.stats.filament_mm, "the swap moves filament between the tools");
        assert_eq!(r.stats.filament_mm, fresh.stats.filament_mm, "each part prints on its new tool");
        assert!(r.gcode == fresh.gcode, "the settled slice on the new tools differs from slicing it from scratch");
    }

    /// A part painted by position whose painted colour is mapped anew (the same paint, its slots
    /// on another tool): the painted slot plans with the new tool, and the settled slice is a
    /// fresh engine's on it.
    #[test]
    fn a_painted_colour_on_another_tool_plans_with_it() {
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 12.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let frames = vec![Frame { local, offset: [150.0, 120.0, 0.0], field: None }];
        let plate_on = |tool: u32| {
            let mut paint = ball_paint([154.0, 120.0, 6.0]);
            paint.colors[1].filament = Some(tool);
            Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![Part { body_of: None, print: Vec::new(), print_mesh: None, paint: Some(paint), object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: mesh.clone(), field_bounds: None, field_floor: None, ..Default::default() }] }
        };
        let mut s = (*setup()).clone();
        s.filaments.push(s.filaments[0].clone());
        s.filament_map.push(1);
        s.filament_colours.push(None);
        let (p0, p1) = (plate_on(2), plate_on(3));
        let input = |id: u64, p: &Plate| {
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(frames.clone()));
            i
        };
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, input(1, &p1));
            settled(&rx, 1)
        };
        assert_eq!(fresh.tools, vec![0, 2], "the ball prints on tool 3");
        assert_eq!(fresh.stats.used, vec![0, 1], "the job has only the tools that print");
        let (e, rx) = engine();
        e.settle(1, input(1, &p0));
        let _ = settled(&rx, 1);
        e.settle(2, input(2, &p1));
        let r = settled(&rx, 2);
        assert_eq!(r.tools, fresh.tools, "the ball prints on its new tool");
        assert!(r.gcode == fresh.gcode, "the settled slice on the new tool differs from slicing it there from scratch");
    }

    /// Paint in colours that all print on the part's own tool reaches no path: moving it plans no
    /// layer and leaves the G-code as it was, byte for byte.
    #[test]
    fn a_paint_edit_on_no_other_tool_plans_nothing() {
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 12.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let frames = vec![Frame { local, offset: [150.0, 120.0, 0.0], field: None }];
        let plate_at = |z: f64| {
            let mut paint = ball_paint([154.0, 120.0, z]);
            paint.colors[1].filament = Some(1);
            Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![Part { body_of: None, print: Vec::new(), print_mesh: None, paint: Some(paint), object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: mesh.clone(), field_bounds: None, field_floor: None, ..Default::default() }] }
        };
        let input = |id: u64, p: &Plate| {
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(frames.clone()));
            i
        };
        let (e, rx) = engine();
        e.settle(1, input(1, &plate_at(3.0)));
        let first = settled(&rx, 1);
        let before = e.part_work();
        e.settle(2, input(2, &plate_at(9.0)));
        let edited = settled(&rx, 2);
        let after = e.part_work();
        assert_eq!((after[0].0 - before[0].0, after[0].1 - before[0].1), (0, 0), "no layer traced or planned");
        assert!(edited.gcode == first.gcode, "the G-code changed");
    }

    /// While a part moves only contours are published (the moved part at
    /// its new offset); on release the toolpaths follow.
    #[test]
    fn contours_while_moving_toolpaths_after() {
        let (e, rx) = engine();
        let plate = Arc::new(plate());
        e.set_input(input(&plate));
        e.set_transform(1, translate(-50.0, 30.0));
        let moved = Pt::from_mm(-50.0, 30.0);
        loop {
            match rx.recv().expect("contours") {
                LiveEvent::Contours { parts, .. } if parts[1].1 == moved => break,
                LiveEvent::Toolpaths { parts, .. } => assert!(parts[1].1 != moved, "no toolpaths while moving"),
                _ => {}
            }
        }
        e.release();
        let mut layers = 0;
        loop {
            match rx.recv().expect("toolpaths") {
                LiveEvent::PartLayers { layers: l, .. } => layers += l.len(),
                LiveEvent::Toolpaths { parts, .. } if parts[1].1 == moved => break,
                _ => {}
            }
        }
        assert!(layers > 0, "the plans were streamed");
    }

    /// A geometry edit plans each layer of the dirty box once, leaves the
    /// other part alone, and settles to the fresh slice of the edited plate.
    #[test]
    fn geometry_edit_plans_each_dirty_layer_once() {
        let p0 = plate();
        let mut p1 = p0.clone();
        for q in &mut p1.parts[1].mesh.positions {
            if q[2] > 1.0 {
                q[2] = 9.0;
            }
        }
        let fresh1 = crate::plate::slice_plate(&setup(), &p1).unwrap();
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, (*setup()).clone(), Arc::new(p0.clone()), Arc::new(Vec::new())));
        let _ = settled(&rx, 1);
        let before = e.layers_computed();
        e.settle(2, LiveInput::ready(2, 1, (*setup()).clone(), Arc::new(p1.clone()), Arc::new(Vec::new())));
        let r = settled(&rx, 2);
        let box_layers = fresh1.layers().iter().filter(|l| l.objects.iter().any(|o| o.object == 1)).count() as u64;
        let computed = e.layers_computed() - before;
        assert_eq!(computed, box_layers, "every dirty layer is planned exactly once");
        assert!(r.gcode == fresh1.gcode, "the incremental slice differs from the fresh one");
    }

    /// A top-layers edit of an adaptive part keeps its warp: it solves none, and its viewed layer
    /// plans from the window's own contours. The parts: a cube, and a field post painted by
    /// position whose paint skin reaches past the window's shell context (a field part asserts
    /// that it is given every contour it reads).
    #[test]
    fn a_shell_edit_reuses_the_parts_warp_for_its_viewed_layer() {
        use makepad_csg_sdf::SdfNode;
        let mut cube_plate = plate();
        cube_plate.parts.truncate(1);
        cube_plate.parts[0].mesh = cube([96.0, 96.0, 0.0], [8.0; 3]);
        // A 12 mm post 20 mm tall (model Y up), a ball of tool 2 on its +X wall.
        let shape = Arc::new(SdfShape { root: SdfNode::Box { size: [12.0, 20.0, 12.0], radius: 0.0 }, min: [-6.5, -10.5, -6.5], max: [6.5, 10.5, 6.5], materials: Vec::new() });
        let local = Arc::new(cube([-6.0, -6.0, 0.0], [12.0, 12.0, 20.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let post = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![Part { paint: Some(ball_paint([156.0, 120.0, 10.0])), object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], mesh, ..Default::default() }] };
        let place = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 10.0]];
        let frames = Arc::new(vec![Frame { local, offset: [150.0, 120.0, 0.0], field: Some(PartField::new(shape, place)) }]);
        // Each viewed at its middle, where the post's paint skin lies inside it both ways.
        for (name, p, frames, mut setup, focus) in [("cube", cube_plate, None, setup().keep(&[0]), 4.0), ("painted post", post, Some(frames), (*setup()).clone(), 10.0)] {
            let p = Arc::new(p);
            for (k, v) in [("sparse_infill_pattern", "gyroid"), ("adaptive_infill_mode", "lobes"), ("sparse_infill_density", "40%"),
                ("layer_height", "0.25"), ("initial_layer_print_height", "0.25"), ("top_shell_layers", "4"), ("fab_paint_skin_depth", "4")] {
                setup.process.values.set_str(k, v);
            }
            let (e, rx) = engine();
            e.set_focus_z(Some(focus));
            let input = |id, s| {
                let mut i = LiveInput::ready(1, id, s, p.clone(), Arc::new(Vec::new()));
                i.frames = frames.clone();
                i
            };
            e.settle(1, input(1, setup.clone()));
            let _ = settled(&rx, 1);
            idle(&e);
            let solves = grade::solves();
            let cached = || {
                let c = e.shared.caches.lock().unwrap();
                let (key, warp) = c.grades[0].as_ref().expect("the finished revision keeps its part's warp");
                assert!(warp.graded, "the adaptive {name} must have a graded interior");
                (*key, Arc::downgrade(warp))
            };
            let (key, first) = cached();
            let planned = e.layers_computed();
            setup.process.values.set_str("top_shell_layers", "5");
            e.settle(2, input(2, setup));
            let mut first_cut = None;
            loop {
                match rx.recv().expect("the edited revision settles") {
                    LiveEvent::PartCut { part: 0, layers, stale, .. } if first_cut.is_none() => {
                        let pending: usize = stale.iter().map(|&(lo, hi)| (hi - lo) as usize).sum();
                        first_cut = Some((layers.len(), pending));
                    }
                    LiveEvent::Settled { tag: 2, result, .. } => { result.expect("the shell edit slices"); break; }
                    _ => {}
                }
            }
            idle(&e);
            let (total, pending) = first_cut.expect("the shell edit publishes a focus cut");
            assert!(0 < pending && pending < total, "the {name}'s warm focus cut must trace a proper window before publishing it ({pending} of {total} pending)");
            assert!(e.layers_computed() > planned, "the {name}'s shell edit must replan model layers");
            assert_eq!(grade::solves(), solves, "the {name}'s shell edit must solve no warp");
            let (new_key, second) = cached();
            assert!(key == new_key && first.ptr_eq(&second), "the revised {name} must keep the same keyed warp");
        }
    }

    /// With a cross-layer pattern (lightning, adaptive cubic) an edit reaches
    /// every layer's infill: the incremental slice is still the fresh one.
    #[test]
    fn cross_layer_patterns_settle_exactly_after_an_edit() {
        for pattern in ["lightning", "adaptivecubic"] {
            let mut s = (*setup()).clone();
            s.process.values.set_str("sparse_infill_pattern", pattern);
            let p0 = plate();
            let mut p1 = p0.clone();
            for q in &mut p1.parts[0].mesh.positions {
                if q[2] > 10.0 {
                    q[2] += 1.0;
                }
            }
            let fresh1 = crate::plate::slice_plate(&s, &p1).unwrap();
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(1, 1, s.clone(), Arc::new(p0), Arc::new(Vec::new())));
            let _ = settled(&rx, 1);
            e.settle(2, LiveInput::ready(2, 1, s.clone(), Arc::new(p1), Arc::new(Vec::new())));
            let r = settled(&rx, 2);
            assert!(r.gcode == fresh1.gcode, "{pattern}: the incremental slice differs from the fresh one");
        }
    }

    /// A 20 x 16 x 6 box minus a radius-4 vertical hole as a typed SDF shape
    /// (model frame: Y up, centred), and the map that stands it on the bed
    /// in its frame (model (x, y, z) → frame (x, -z, y + 3)).
    fn sdf_part() -> PartField {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let root = SdfNode::Combine {
            op: SdfOp::Difference,
            blend: 0.0,
            of: vec![SdfNode::Box { size: [20.0, 6.0, 16.0], radius: 0.0 }, SdfNode::Cylinder { radius: 4.0, top_radius: 4.0, height: 8.0 }],
        };
        let shape = Arc::new(SdfShape { root, min: [-10.5, -3.5, -8.5], max: [10.5, 3.5, 8.5], materials: Vec::new() });
        PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 3.0]])
    }

    /// Its display mesh in its frame: the plain box (so a slice from the
    /// mesh would show no hole).
    fn sdf_part_mesh() -> PartMesh {
        cube([-10.0, -8.0, 0.0], [20.0, 16.0, 6.0])
    }

    pub(super) fn sdf_plate(offset: [f64; 3]) -> (Plate, Vec<Frame>) {
        let base = plate();
        let local = Arc::new(sdf_part_mesh());
        let mut m = (*local).clone();
        m.translate(offset);
        let part = Part { mesh: m, ..base.parts[1].clone() };
        // A one-layer pad of mesh beside the field part (not the cap on its stem: cheap to slice).
        let pad = Part { mesh: cube([96.0, 96.0, 0.0], [8.0, 8.0, 0.4]), ..base.parts[0].clone() };
        let (c, mut pad_local) = ([100.0, 100.0], pad.mesh.clone());
        pad_local.translate([-c[0], -c[1], 0.0]);
        let frames = vec![Frame { local: Arc::new(pad_local), offset: [c[0], c[1], 0.0], field: None }, Frame { local, offset, field: Some(sdf_part()) }];
        (Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![pad, part] }, frames)
    }

    /// A model-frame (Y up) node moved by `at` and turned by `rotate` (degrees).
    fn placed(at: [f64; 3], rotate: [f64; 3], of: makepad_csg_sdf::SdfNode) -> makepad_csg_sdf::SdfNode {
        makepad_csg_sdf::SdfNode::Transform { at, rotate, scale: 1.0, of: Box::new(of) }
    }

    /// Two thin flat ellipsoids crossed at 45 degrees, their crossing at a coarse cell's centre:
    /// the cell's corners lie on both mid planes, where the estimate overstates the depth about
    /// 120 times, and the notches between the walls are in the cell. The part's source, its
    /// coarse search at the slope and window its clearance proves, traces every layer as a
    /// search that skips no cell does. At a distance's slope over every value the search skips
    /// the crossing: the test sees what it guards.
    #[test]
    fn the_coarse_search_skips_no_thin_wall() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let wall = |turn: f64| placed([0.0; 3], [0.0, 0.0, turn], SdfNode::Ellipsoid { radii: [0.25, 30.0, 3.0] });
        let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of: vec![wall(45.0), wall(-45.0)] };
        // the coarse nodes stand on the world's whole mm: the crossing at the half
        let shape = Arc::new(SdfShape { root, min: [-21.5, -21.5, -3.0], max: [21.5, 21.5, 3.0], materials: Vec::new() });
        let pf = PartField::new(shape, [[1.0, 0.0, 0.0, 0.5], [0.0, 1.0, 0.0, 0.5], [0.0, 0.0, 1.0, 3.0]]);
        let zs = [2.6, 3.0, 3.35, 4.1];
        // a window of 0 proves no cell clear: the search skips none
        let at = |lipschitz: f64, window: f64, zs: &[f64]| {
            let mut s = SdfSource::new(pf.field().unwrap(), ([-21.0, -21.0, 0.0], [22.0, 22.0, 6.0]));
            (s.params.lipschitz, s.params.window) = (lipschitz, window);
            s.contours(zs)
        };
        let rings = |layer: &[ExPolygon]| layer.iter().map(|e| 1 + e.holes.len()).sum::<usize>();
        let area = |layer: &[ExPolygon]| layer.iter().map(|e| e.area_mm2()).sum::<f64>();
        let same = |a: &[ExPolygon], b: &[ExPolygon]| rings(a) == rings(b) && (area(a) - area(b)).abs() <= 1e-9 * area(b);
        let got = pf.source().unwrap().contours(&zs);
        for (&z, g) in zs.iter().zip(&got) {
            let all = at(pf.plane_slope(z).lipschitz, 0.0, &[z]);
            assert!(same(g, &all[0]), "layer {z}: {} rings of {:.4} mm2, a search that skips none {} of {:.4}", rings(g), area(g), rings(&all[0]), area(&all[0]));
        }
        assert!(at(1.0, f64::INFINITY, &zs).iter().zip(&at(1.0, 0.0, &zs)).any(|(g, a)| !same(g, a)), "a distance's slope at every value skips the crossing");
    }

    /// A small L bracket with 23 holes: a 30 x 18 x 5 foot with 8 vertical holes and a
    /// 30 x 24 x 5 wall (filament 2, through a material slot) with 15 horizontal ones, a
    /// blended rib and a row of instanced bosses. Stood on the bed like [`sdf_part`] (model
    /// Y is frame Z).
    fn bracket() -> PartField {
        use makepad_csg_sdf::{SdfNode, SdfOp, SdfPlace};
        let hole = |h: f64| SdfNode::Cylinder { radius: 1.5, top_radius: 1.5, height: h };
        let foot = placed([0.0, 2.5, 0.0], [0.0; 3], SdfNode::Box { size: [30.0, 5.0, 18.0], radius: 0.0 });
        let wall = SdfNode::Material { slot: 1, within: None, of: Box::new(placed([0.0, 14.5, -6.5], [0.0; 3], SdfNode::Box { size: [30.0, 24.0, 5.0], radius: 0.5 })) };
        let rib = placed([0.0, 7.0, -3.5], [45.0, 0.0, 0.0], SdfNode::Box { size: [3.0, 10.0, 3.0], radius: 0.0 });
        let boss = SdfNode::Cylinder { radius: 1.5, top_radius: 1.5, height: 3.0 };
        let places = (0..4).map(|i| SdfPlace { at: [-9.0 + 6.0 * i as f64, 6.5, 5.0], ..SdfPlace::IDENTITY }).collect();
        let body = SdfNode::Combine { op: SdfOp::Union, blend: 2.0, of: vec![foot, wall, rib, SdfNode::Instance { places, of: Box::new(boss) }] };
        let mut of = vec![body];
        for i in 0..4 {
            for j in 0..2 {
                of.push(placed([-10.5 + 7.0 * i as f64, 2.5, 6.0 * j as f64], [0.0; 3], hole(8.0)));
            }
        }
        for i in 0..5 {
            for j in 0..3 {
                of.push(placed([-12.0 + 6.0 * i as f64, 8.0 + 6.0 * j as f64, -6.5], [90.0, 0.0, 0.0], hole(8.0)));
            }
        }
        let root = SdfNode::Combine { op: SdfOp::Difference, blend: 0.0, of };
        let shape = Arc::new(SdfShape { root, min: [-16.0, -0.5, -10.0], max: [16.0, 27.5, 10.0], materials: Vec::new() });
        PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.5]]).with_states(vec![0, 2])
    }

    /// A hanging chain of 10 links (tori, alternate links turned a quarter),
    /// standing on the bed.
    fn chain() -> PartField {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let of = (0..10).map(|i| placed([0.0, 6.0 + 7.0 * i as f64, 0.0], [90.0, if i % 2 == 0 { 0.0 } else { 90.0 }, 0.0], SdfNode::Torus { radius: 4.5, tube: 1.2 })).collect();
        let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of };
        let shape = Arc::new(SdfShape { root, min: [-6.5, -0.5, -6.5], max: [6.5, 76.5, 6.5], materials: Vec::new() });
        PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.5]])
    }

    /// Mesh balls and cables blended up a post on a foot a mesh ball is cut out of, with a ball
    /// read as a kernel on top: the leaves a tree reads only as far as bounds need, at heights
    /// apart (most of them culled from each layer).
    fn cages() -> PartField {
        use makepad_csg_sdf::mesh_field::{MeshData, MeshField};
        use makepad_csg_sdf::{SdfKernel, SdfNode, SdfOp, TubeCurve, Tubes};
        let ball = |r: f64| {
            let (rings, segments) = (10u32, 20u32);
            let mut positions = vec![[0.0, r as f32, 0.0]];
            for i in 1..rings {
                let phi = std::f64::consts::PI * i as f64 / rings as f64;
                for j in 0..segments {
                    let theta = std::f64::consts::TAU * j as f64 / segments as f64;
                    positions.push([(r * phi.sin() * theta.cos()) as f32, (r * phi.cos()) as f32, (r * phi.sin() * theta.sin()) as f32]);
                }
            }
            positions.push([0.0, -r as f32, 0.0]);
            let south = positions.len() as u32 - 1;
            let v = |i: u32, j: u32| 1 + (i - 1) * segments + j % segments;
            let mut triangles = Vec::new();
            for j in 0..segments {
                triangles.push([0, v(1, j + 1), v(1, j)]);
                for i in 1..rings - 1 {
                    triangles.push([v(i, j), v(i + 1, j + 1), v(i + 1, j)]);
                    triangles.push([v(i, j), v(i, j + 1), v(i + 1, j + 1)]);
                }
                triangles.push([south, v(rings - 1, j), v(rings - 1, j + 1)]);
            }
            SdfNode::Mesh(Arc::new(MeshField::new(MeshData { positions, triangles })))
        };
        let foot = SdfNode::Combine { op: SdfOp::Difference, blend: 0.5, of: vec![placed([0.0, 1.5, 0.0], [0.0; 3], SdfNode::Box { size: [16.0, 3.0, 16.0], radius: 0.0 }), placed([4.0, 3.0, 0.0], [0.0; 3], ball(2.5))] };
        let post = placed([0.0, 13.0, 0.0], [0.0; 3], SdfNode::Box { size: [2.0, 22.0, 2.0], radius: 0.3 });
        let cable = |x: f64, z: f64| TubeCurve { pts: vec![[x, 4.0, z, 0.7], [-x * 0.5, 10.0, z + 1.0, 0.5], [x, 16.0, -z, 0.6], [0.0, 22.0, 0.0, 0.8]], slot: 0 };
        let cables = SdfNode::Tubes(Arc::new(Tubes::new(vec![cable(5.0, 2.0), cable(-5.0, -2.0)], 0.0)));
        let top = SdfNode::Kernel(SdfKernel { key: 7, field: Arc::new(makepad_csg_sdf::SdfSphere::new(Vec3d::new(0.0, 0.0, 0.0), 3.0)), splash: None, bounds: Some(([-3.0; 3], [3.0; 3])), solid: None });
        let of = vec![foot, post, placed([-4.0, 7.0, 0.0], [0.0; 3], ball(3.0)), placed([4.0, 13.0, 1.0], [0.0; 3], ball(2.5)), placed([-3.0, 19.0, -1.0], [0.0; 3], ball(3.0)), cables, placed([0.0, 26.0, 0.0], [0.0; 3], top)];
        let root = SdfNode::Combine { op: SdfOp::Union, blend: 1.0, of };
        let shape = Arc::new(SdfShape { root, min: [-8.5, -0.5, -8.5], max: [8.5, 29.5, 8.5], materials: Vec::new() });
        PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.5]])
    }

    /// The part's source with and without the per-layer cull.
    fn culled_and_whole(pf: &PartField) -> (SdfSource, SdfSource) {
        let (m, (a, b)) = (pf.to_frame, (pf.shape.min, pf.shape.max));
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for k in 0..8 {
            let c = [if k & 1 == 0 { a[0] } else { b[0] }, if k & 2 == 0 { a[1] } else { b[1] }, if k & 4 == 0 { a[2] } else { b[2] }];
            for r in 0..3 {
                let v = m[r][0] * c[0] + m[r][1] * c[1] + m[r][2] * c[2] + m[r][3];
                lo[r] = lo[r].min(v);
                hi[r] = hi[r].max(v);
            }
        }
        let whole = |slab: bool| {
            let src = SdfSource::new(pf.field().unwrap(), (lo, hi));
            let src = if slab { src.with_slab(pf.slab((lo, hi))) } else { src };
            match pf.material() {
                Some(m) => src.with_material(m),
                None => src,
            }
        };
        (whole(true), whole(false))
    }

    fn node_count(n: &makepad_csg_sdf::SdfNode) -> usize {
        use makepad_csg_sdf::SdfNode::*;
        1 + match n {
            Combine { of, .. } => of.iter().map(node_count).sum(),
            Shell { of, .. } | Round { of, .. } | Transform { of, .. } | Material { of, .. } | Id { of, .. } | Bone { of, .. } | Deform { of, .. } | Instance { of, .. } => node_count(of),
            _ => 0,
        }
    }

    /// Culled to each layer's slab, a many-feature part traces exactly the segments (so the
    /// regions: they are a function of the segments), the paint and the slope profile of its
    /// whole tree, and the cull does drop most of its features. Layers are sampled every
    /// `step` mm, which puts some of them inside the cull's margin of a feature's edge.
    #[test]
    fn slab_cull_traces_exactly() {
        for (name, pf, step) in [("bracket", bracket(), 2.5), ("chain", chain(), 1.3)] {
            let (culled, whole) = culled_and_whole(&pf);
            let top = whole.bounds.1[2];
            let zs: Vec<f64> = (0..).map(|i| 0.1 + step * i as f64).take_while(|z| *z < top).collect();
            let full = node_count(&pf.shape.root);
            let mut fewest = full;
            for &z in &zs {
                assert_eq!(culled.segments(z), whole.segments(z), "{name}: layer {z} differs");
                let m = culled.slab_margin_at(z);
                let frame = pf.to_frame;
                let into = |p: [f64; 3]| {
                    let d = [p[0] - frame[0][3], p[1] - frame[1][3], p[2] - frame[2][3]];
                    std::array::from_fn::<f64, 3, _>(|c| frame[0][c] * d[0] + frame[1][c] * d[1] + frame[2][c] * d[2])
                };
                let (lo, hi) = whole.bounds;
                let region = makepad_csg_sdf::bounds::map_bounds(&([lo[0] - m, lo[1] - m, z - m], [hi[0] + m, hi[1] + m, z + m]), into);
                fewest = fewest.min(makepad_csg_sdf::cull(&pf.shape.root, &region).map_or(0, |n| node_count(&n)));
            }
            assert!(fewest * 3 < full, "{name}: the cull kept {fewest} of {full} nodes");
            if whole.material.is_some() {
                // The same regions into both: the paint is what differs.
                let slices = culled.contours(&zs);
                let p = PaintParams { top_layers: 3, bottom_layers: 3, shrink: 0.5, max_width: 0.0, interlocking_depth: 0.0 };
                assert!(culled.paint_regions(&zs, &slices, &p) == whole.paint_regions(&zs, &slices, &p), "{name}: paint differs");
            }
            let (sa, sb) = (culled.slope_profile(4.0).unwrap(), whole.slope_profile(4.0).unwrap());
            let bad: Vec<_> = (0..sa.nz.len()).filter(|&k| sa.nz[k] != sb.nz[k]).map(|k| (k, sa.nz[k], sb.nz[k])).take(5).collect();
            assert!(bad.is_empty() && sa.flats == sb.flats, "{name}: slope profile differs: nz {bad:?}, flats {:?} vs {:?}", sa.flats, sb.flats);
        }
    }

    /// The part's layers as a tracer that reads every value in full would trace them: each
    /// layer's slab culled, its values read a batch at a time whatever the tracer's reach.
    fn read_in_full(pf: &PartField) -> SdfSource {
        let (culled, _) = culled_and_whole(pf);
        let (lo, hi) = culled.bounds;
        let (shape, frame) = (pf.shape.clone(), pf.to_frame);
        let into = move |p: [f64; 3]| {
            let d = [p[0] - frame[0][3], p[1] - frame[1][3], p[2] - frame[2][3]];
            std::array::from_fn::<f64, 3, _>(|c| frame[0][c] * d[0] + frame[1][c] * d[1] + frame[2][c] * d[2])
        };
        SdfSource::new(pf.field().unwrap(), (lo, hi)).with_slab(Arc::new(move |z0: f64, z1: f64| {
            let g = 0.5 * (z1 - z0);
            let region = makepad_csg_sdf::bounds::map_bounds(&([lo[0] - g, lo[1] - g, z0], [hi[0] + g, hi[1] + g, z1]), into);
            let Some(node) = makepad_csg_sdf::cull(&shape.root, &region).map(Arc::new) else {
                return Slab { field: Arc::new(|_, _, _| f64::MAX), many: None, material: None };
            };
            let n = node.clone();
            let field: makepad_fab_slicer::sdf::Field3 = Arc::new(move |x: f64, y: f64, z: f64| {
                let q = into([x, y, z]);
                makepad_csg_sdf::distance(&n, Vec3d::new(q[0], q[1], q[2]))
            });
            let many: makepad_fab_slicer::sdf::Field3Many = Arc::new(move |pts: &[[f64; 3]], _: f64, out: &mut [f64]| {
                let q: Vec<Vec3d> = pts.iter().map(|p| {
                    let q = into(*p);
                    Vec3d::new(q[0], q[1], q[2])
                }).collect();
                makepad_csg_sdf::distance_many(&node, &q, out)
            });
            Slab { field, many: Some(many), material: None }
        }))
    }

    /// A field part's layers read through its chunks, each tree only as far as the tracer's
    /// reaches need, trace the segments of every value read in full, bit for bit: meshes, cables
    /// and a kernel blended up a post, a many-feature bracket and a chain. Prints what the layers
    /// cost each way.
    #[test]
    fn reads_as_far_as_bounds_need_trace_the_segments_of_full_reads() {
        for (name, pf, step) in [("cages", cages(), 0.7), ("bracket", bracket(), 2.5), ("chain", chain(), 1.3)] {
            let ((bounded, _), full) = (culled_and_whole(&pf), read_in_full(&pf));
            let zs: Vec<f64> = (0..).map(|i| 0.1 + step * i as f64).take_while(|z| *z < bounded.bounds.1[2]).collect();
            let (mut tb, mut tf) = (0.0, 0.0);
            for &z in &zs {
                let t = std::time::Instant::now();
                let got = bounded.segments(z);
                tb += t.elapsed().as_secs_f64();
                let t = std::time::Instant::now();
                let want = full.segments(z);
                tf += t.elapsed().as_secs_f64();
                assert!(got == want, "{name}: layer {z}: {} segments read as far as bounds need, {} read in full", got.len(), want.len());
            }
            println!("{name}: {} layers, {:.1} ms read as far as bounds need, {:.1} ms read in full", zs.len(), tb * 1e3, tf * 1e3);
        }
    }

    /// A touch looks for a driver to stop only after its new revision is in: by then the older
    /// driver may have ended and this revision's started (the caller preempted in between, as on
    /// a loaded machine). That driver runs this input and goes on. A seeded drag of the field's
    /// hole ends in a settle whose touch interleaves so: it settles, rather than being served
    /// with its viewed layers alone ("Slicing... 0%" for good). The pool holds every run's
    /// background polls until the test lets them go.
    #[test]
    fn a_touch_leaves_its_own_revisions_driver_running() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        type Job = Box<dyn FnOnce() + Send>;
        let (e, rx) = engine();
        // Viewed polls run at once; the others wait here while it is Some.
        let held: Arc<Mutex<Option<Vec<Job>>>> = Arc::new(Mutex::new(Some(Vec::new())));
        let h = held.clone();
        e.set_resume(Arc::new(move |_| {
            let h = h.clone();
            Arc::new(move |urgency, job| {
                let mut held = h.lock().unwrap();
                match held.as_mut() {
                    Some(jobs) if urgency != Urgency::Viewed => jobs.push(job),
                    _ => { drop(held); std::thread::spawn(job); }
                }
            })
        }));
        // A Height drag's steps: the field part's hole (a new content each step).
        let input = |id: u64, hole: f64| {
            let root = SdfNode::Combine { op: SdfOp::Difference, blend: 0.0,
                of: vec![SdfNode::Box { size: [20.0, 6.0, 16.0], radius: 0.0 }, SdfNode::Cylinder { radius: hole, top_radius: hole, height: 8.0 }] };
            let shape = Arc::new(SdfShape { root, min: [-10.5, -3.5, -8.5], max: [10.5, 3.5, 8.5], materials: Vec::new() });
            let (p, mut f) = sdf_plate([150.0, 120.0, 0.0]);
            f[1].field = Some(PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 3.0]]));
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f));
            i
        };
        let mut seed = 0x5eed_u64;
        let mut hole = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            2.5 + (seed >> 40) as f64 / (1u64 << 24) as f64 * 3.0
        };
        for id in 1..=6 {
            e.set_input(input(id, hole()));
        }
        // The drag's last driver drew its viewed layers and waits with the rest.
        let last = e.shared.state.lock().unwrap().revision;
        e.shared.wait_for(|| e.shared.drive.lock().unwrap().driver.as_ref().is_some_and(|d| d.revision() == last && d.waiting()));
        let shared = e.shared.clone();
        *e.shared.touched.lock().unwrap() = Some(Box::new(move || {
            // Between the touch's revision and its look: the background goes on, the last driver
            // sees the newer revision and ends, and the settle's driver starts.
            for job in held.lock().unwrap().take().unwrap() { std::thread::spawn(job); }
            shared.wait_for(|| shared.drive.lock().unwrap().driver.as_ref().is_some_and(|d| d.revision() > last));
        }));
        e.settle(7, input(7, hole()));
        // Its Settled event goes out before its driver ends.
        e.wait_idle();
        let result = rx.try_iter().find_map(|event| match event { LiveEvent::Settled { tag: 7, result, .. } => Some(result.is_ok()), _ => None });
        assert_eq!(result, Some(true), "the settle was served with its viewed layers alone");
    }

    /// A pure SDF part is sliced from its field: the engine settles to the
    /// from-scratch slice of the same frames, the hole is a true circle, and
    /// a part that only moved is not planned again.
    #[test]
    fn sdf_parts_slice_from_the_field() {
        let (p0, f0) = sdf_plate([150.0, 120.0, 0.0]);
        let (p1, f1) = sdf_plate([170.5, 95.25, 0.0]);
        let fresh0 = slice_frames(&setup(), &p0, &f0, &[], None).unwrap();
        let fresh1 = slice_frames(&setup(), &p1, &f1, &[], None).unwrap();
        let (e, rx) = engine();
        let input = |id: u64, p: &Plate, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        e.settle(1, input(1, &p0, &f0));
        let r0 = settled(&rx, 1);
        assert!(r0.gcode == fresh0.gcode, "the settled SDF slice differs from the fresh one");
        assert!(r0.sliced[1].field.is_some(), "the SDF part was not sliced from its field");
        let planned = e.parts_planned();
        e.settle(2, input(2, &p1, &f1));
        let r1 = settled(&rx, 2);
        assert!(r1.gcode == fresh1.gcode, "the moved SDF slice differs from the fresh one");
        assert_eq!(e.parts_planned(), planned, "a moved SDF part was planned again");
        // The field's cut: the box minus a true circle (the mesh path has no
        // hole at all here, its display mesh is the plain box).
        let src = sdf_part().source().unwrap();
        let cut = src.contours(&[3.0]).pop().unwrap();
        assert_eq!(cut.len(), 1);
        assert_eq!(cut[0].holes.len(), 1);
        let area = cut[0].area_mm2();
        let want = 20.0 * 16.0 - std::f64::consts::PI * 16.0;
        // Chords inside the circle (simplified to 12 microns) leave a little more.
        assert!(area > want && area - want < 0.2, "area {area} mm², want {want}");
    }

    /// Two parts of one body, a field part and a mesh bar from its middle out of its side, settle
    /// glued to their fresh slice: the bar has no layers of its own, the field part's are the
    /// union. So does each edit after: the bar moved, the group parted and glued again, the field
    /// part moved.
    #[test]
    fn a_glued_group_settles_to_its_fresh_slice() {
        let plate_of = |at: [f64; 3], dx: f64, glued: bool| {
            let (mut p, mut f) = sdf_plate(at);
            let bar = cube([at[0] + dx, at[1] - 3.0, 1.0], [20.0, 6.0, 3.0]);
            p.parts.push(Part { mesh: bar.clone(), object: "bar".into(), name: "bar".into(), ..p.parts[1].clone() });
            f.push(Frame { local: Arc::new(bar), offset: [0.0; 3], field: None });
            if glued {
                for part in &mut p.parts[1..] {
                    part.body_of = Some("body".into());
                }
            }
            (p, f)
        };
        let input = |id: u64, p: &Plate, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, (*setup()).clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        let (p, f) = plate_of([150.0, 120.0, 0.0], 0.0, false);
        let apart = slice_frames(&setup(), &p, &f, &[], None).unwrap();
        let (e, rx) = engine();
        for (tag, at, dx, glued) in [(1, [150.0, 120.0, 0.0], 0.0, true), (2, [150.0, 120.0, 0.0], 2.0, true), (3, [150.0, 120.0, 0.0], 2.0, false), (4, [150.0, 120.0, 0.0], 2.0, true), (5, [151.5, 119.25, 0.0], 2.0, true)] {
            let (p, f) = plate_of(at, dx, glued);
            let fresh = slice_frames(&setup(), &p, &f, &[], None).unwrap();
            let bar_layers = fresh.toolpaths.layers.iter().filter(|l| l.objects.iter().any(|o| o.object == 2 && !o.slices.is_empty())).count();
            assert_eq!(bar_layers == 0, glued, "settle {tag}: glued, the bar has no layers of its own ({bar_layers})");
            if tag == 1 {
                assert!(fresh.gcode != apart.gcode, "glued and apart print differently");
            }
            e.settle(tag, input(tag, &p, &f));
            let r = settled(&rx, tag);
            assert!(r.gcode == fresh.gcode, "settle {tag}: the slice differs from its fresh one");
        }
    }

    /// A field part with a painted half (material slot 1 on filament 1; the part is filament
    /// 2) is sliced from its field in both filaments, the painted windows' inventory and layers
    /// stream once each with the focus first, and the engine settles to the from-scratch
    /// slice. Then brush strokes (its material states change, its shape does not: undone, then
    /// made again) re-trace no contours (the shape's changed Z range is empty), while the paint
    /// split and the plans follow the new colours: each settle is the fresh slice of its states.
    #[test]
    fn a_painted_field_part_settles_to_its_fresh_slice_through_brush_strokes() {
        use makepad_csg_sdf::{SdfMaterial, SdfNode, SdfOp};
        let body = SdfNode::Box { size: [20.0, 6.0, 16.0], radius: 0.0 };
        let half = SdfNode::Transform { at: [5.0, 0.0, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: [10.0, 10.0, 20.0], radius: 0.0 }) };
        let painted = SdfNode::Material { slot: 1, within: None, of: Box::new(SdfNode::Combine { op: SdfOp::Intersection, blend: 0.0, of: vec![body.clone(), half] }) };
        let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of: vec![painted, body] };
        let shape = Arc::new(SdfShape { root, min: [-10.5, -3.5, -8.5], max: [10.5, 3.5, 8.5], materials: vec![SdfMaterial::default(), SdfMaterial::default()] });
        let plain = PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 3.0]]);
        let field = plain.clone().with_states(vec![0, 1]);
        assert_ne!(plain.content, field.content, "the colours are part of the content key");
        assert_eq!(plain.clone().with_states(vec![0, 0]).content, plain.content, "all-own colours are uncoloured");
        assert!(field.source().unwrap().painted());
        let (p, f0) = sdf_plate([150.0, 120.0, 0.0]);
        let frames = |field: &PartField| {
            let mut f = f0.clone();
            f[1].field = Some(field.clone());
            f
        };
        let mut thick = (*setup()).clone();
        thick.process.values.set_str("layer_height", "0.4");
        let input = |id: u64, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, thick.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        let (fresh_painted, fresh_plain) = (slice_frames(&thick, &p, &frames(&field), &[], None).unwrap(), slice_frames(&thick, &p, &frames(&plain), &[], None).unwrap());
        assert_eq!(fresh_painted.stats.used, vec![0, 1], "both filaments print");
        let (e, rx) = engine();
        e.set_focus_z(Some(3.0));
        e.settle(1, input(1, &frames(&field)));
        let (mut regions, mut total, mut focus) = (0, 0, 0);
        let mut seen = std::collections::BTreeSet::new();
        let mut supported = false;
        let r = loop {
            match rx.recv().expect("painted slice") {
                LiveEvent::PartCut { part: 1, layers, .. } => focus = layers.partition_point(|(z, _, _)| *z < 3.0) as u32,
                LiveEvent::PartRegions { part: 1, regions: r, total: t, .. } => {
                    assert_eq!(regions, 0, "one inventory for all painted windows");
                    (regions, total) = (r, t);
                }
                LiveEvent::PartLayers { part: 1, region, layers, .. } => {
                    assert!(!supported);
                    for (index, _) in layers {
                        if seen.is_empty() { assert_eq!(index, focus, "painted focus is first"); }
                        assert!(seen.insert((region, index)), "each painted model layer is final once");
                    }
                }
                LiveEvent::PartSupports { part: 1, .. } => {
                    assert_eq!(seen.len(), (regions * total) as usize, "all regions complete before supports");
                    supported = true;
                }
                LiveEvent::Settled { tag: 1, result, .. } => break result.unwrap(),
                _ => {}
            }
        };
        assert_eq!(regions, 2);
        assert!(supported);
        assert!(r.gcode == fresh_painted.gcode, "the settled painted SDF slice differs from the fresh one");
        // The strokes: undone, then made again. Neither traces a layer.
        let traced = e.traced_count();
        for (k, (field, fresh)) in [(&plain, &fresh_plain), (&field, &fresh_painted)].into_iter().enumerate() {
            let tag = k as u64 + 2;
            e.settle(tag, input(tag, &frames(field)));
            let r = settled(&rx, tag);
            assert!(r.gcode == fresh.gcode, "settle {tag} after a brush stroke differs from the fresh slice");
        }
        assert_eq!(e.traced_count(), traced, "a brush stroke re-traced contours its shape did not change");
    }

    /// The layer in view first: an edited field part's first final model layer is the focus's,
    /// the layers below it come before those above, each is planned once and before supports
    /// and Toolpaths, and the settle is the fresh slice exactly.
    #[test]
    fn an_edited_field_part_plans_its_viewed_layer_first_and_settles_exactly() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.3");
        // A post of height `h` with a bore of radius `r`.
        let field = |r: f64, h: f64| {
            let root = SdfNode::Combine {
                op: SdfOp::Difference,
                blend: 0.0,
                of: vec![SdfNode::Box { size: [12.0, h, 12.0], radius: 0.0 }, SdfNode::Cylinder { radius: r, top_radius: r, height: h + 4.0 }],
            };
            let shape = Arc::new(SdfShape { root, min: [-6.5, -0.5 * h - 0.5, -6.5], max: [6.5, 0.5 * h + 0.5, 6.5], materials: Vec::new() });
            PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.5 * h]])
        };
        let (p, f0) = sdf_plate([150.0, 120.0, 0.0]);
        let frames = |r: f64, h: f64| {
            let mut f = f0.clone();
            f[1].field = Some(field(r, h));
            f
        };
        let input = |id: u64, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        let (e, rx) = engine();
        // The part before the edit is short; the edit makes it taller and bores it wider. The
        // focus is mid-height.
        e.settle(1, input(1, &frames(2.0, 6.0)));
        settled(&rx, 1);
        let z = 12.0;
        e.set_focus_z(Some(z));
        let f = frames(3.0, 24.0);
        let fresh = slice_frames(&s, &p, &f, &[], None).unwrap();
        e.settle(2, input(2, &f));
        let (mut cut, mut first, mut order) = (None, None, Vec::new());
        let mut planned = std::collections::BTreeSet::new();
        let (mut supports, mut toolpaths) = (false, false);
        let r = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartCut { part: 1, layers, .. } => cut = Some(layers),
                LiveEvent::PartLayers { part: 1, layers, .. } => {
                    assert!(!supports, "all model layers precede supports");
                    for (i, _) in &layers {
                        assert!(planned.insert(*i), "layer {i} is planned only once");
                        order.push(*i as usize);
                    }
                    if first.is_none() { first = layers.first().map(|l| l.0 as usize); }
                }
                LiveEvent::PartSupports { part: 1, .. } => {
                    let total = cut.as_ref().expect("contours before supports").len() as u32;
                    assert!(planned.iter().copied().eq(0..total), "every model layer is final before supports");
                    assert!(!supports, "one support pass");
                    supports = true;
                }
                LiveEvent::Toolpaths { .. } => { assert!(supports); toolpaths = true; }
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                _ => {}
            }
        };
        assert!(r.gcode == fresh.gcode, "the focused edit's settle differs from the fresh slice");
        let cut = cut.expect("cuts");
        let focus = cut.partition_point(|(pz, _, _)| *pz < z);
        assert_eq!(first, Some(focus), "the first final model layer is the focus");
        let mut above = false;
        for &i in &order {
            if i > focus { above = true; }
            if i < focus { assert!(!above, "every layer below the focus comes before any above it"); }
        }
        assert!(planned.iter().copied().eq(0..cut.len() as u32), "every model layer is planned");
        assert!(toolpaths, "the assembled plan reaches Toolpaths");
    }

    /// A drag sends inputs faster than they are built: an input a newer one supersedes while it
    /// is built still draws its edited part's viewed layer, and the newest input slices whole.
    #[test]
    fn an_input_superseded_while_it_is_built_draws_its_viewed_layer() {
        use makepad_csg_sdf::SdfNode;
        let s = (*setup()).clone();
        let field = |h: f64| {
            let shape = Arc::new(SdfShape { root: SdfNode::Box { size: [8.0, h, 8.0], radius: 0.0 }, min: [-4.5, -0.5 * h - 0.5, -4.5], max: [4.5, 0.5 * h + 0.5, 4.5], materials: Vec::new() });
            PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.5 * h]])
        };
        let (p, f0) = sdf_plate([150.0, 120.0, 0.0]);
        let input = move |id: u64, h: f64| {
            let mut f = f0.clone();
            f[1].field = Some(field(h));
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f));
            i
        };
        let (e, rx) = engine();
        e.settle(1, input(1, 4.0));
        settled(&rx, 1);
        e.set_focus_z(Some(1.0));
        let shared = Arc::downgrade(&e.shared);
        let newer = input(3, 6.0);
        let built = input(2, 5.0);
        let parts = built.plate.parts.len();
        let rev = e.set_input_with(2, 1, parts, Arc::new(move || {
            // the next drag step's input comes while this one is built
            if let Some(shared) = shared.upgrade() { LiveEngine { shared }.set_input(newer.clone()); }
            built.clone()
        }));
        let mut viewed = false;
        loop {
            match rx.recv().expect("the newest input slices whole") {
                LiveEvent::Viewed { revision, part: 1, .. } if revision == rev => viewed = true,
                LiveEvent::Toolpaths { revision, .. } if revision == rev + 1 => break,
                LiveEvent::Toolpaths { revision, .. } => panic!("revision {revision} sliced whole, not the newest {}", rev + 1),
                _ => {}
            }
        }
        assert!(viewed, "the superseded input drew its edited part's viewed layer");
        idle(&e);
    }

    /// A drag's last step and the commit after it are one content under two inputs: the commit's
    /// viewed layer is the one the superseded step planned, said with no work, and the commit
    /// slices whole.
    #[test]
    fn an_input_of_the_content_a_superseded_one_planned_says_its_viewed_layer() {
        use makepad_csg_sdf::SdfNode;
        let s = (*setup()).clone();
        let (p, mut f) = sdf_plate([150.0, 120.0, 0.0]);
        let shape = Arc::new(SdfShape { root: SdfNode::Box { size: [8.0, 5.0, 8.0], radius: 0.0 }, min: [-4.5, -3.0, -4.5], max: [4.5, 3.0, 4.5], materials: Vec::new() });
        f[1].field = Some(PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 2.5]]));
        let input = move |id: u64| {
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.clone()));
            i
        };
        let (e, rx) = engine();
        e.set_focus_z(Some(1.0));
        let shared = Arc::downgrade(&e.shared);
        let commit = input(3);
        let step = input(2);
        let parts = step.plate.parts.len();
        let rev = e.set_input_with(2, 1, parts, Arc::new(move || {
            // the commit comes while the step is built
            if let Some(shared) = shared.upgrade() { LiveEngine { shared }.set_input(commit.clone()); }
            step.clone()
        }));
        let (mut step_viewed, mut commit_viewed) = (false, None);
        loop {
            match rx.recv().expect("the commit slices whole") {
                LiveEvent::Viewed { revision, part: 1, .. } if revision == rev => step_viewed = true,
                LiveEvent::Viewed { revision, part: 1, plan_ms, .. } if revision == rev + 1 => commit_viewed = Some(plan_ms),
                LiveEvent::Toolpaths { revision, .. } if revision == rev + 1 => break,
                LiveEvent::Toolpaths { revision, .. } => panic!("revision {revision} sliced whole, not the commit's {}", rev + 1),
                _ => {}
            }
        }
        assert!(step_viewed, "the superseded step drew its viewed layer");
        assert_eq!(commit_viewed, Some(0.0), "the commit's viewed layer is the step's, said with no work");
        idle(&e);
    }

    /// Two dirty parts take turns. Moving the slider between events changes the next bands,
    /// keeps the settle, and never plans a layer twice, even across the old focus. Past the
    /// focus a part's window takes every band whose contours are in, so a turn can be several layers.
    #[test]
    fn moving_the_focus_reorders_remaining_layers_without_restarting() {
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.2");
        for (key, value) in [("enable_support", "1"), ("support_type", "normal(auto)"), ("support_style", "snug"), ("support_threshold_angle", "30"), ("support_top_z_distance", "0.2"), ("support_bottom_z_distance", "0.2"), ("independent_support_layer_height", "1")] {
            s.process.values.set_str(key, value);
        }
        let p0 = plate();
        let mut p1 = p0.clone();
        for q in &mut p1.parts[0].mesh.positions {
            if q[0] > 100.0 { q[0] += 1.0; }
        }
        p1.parts[1].mesh = cube([200.0, 100.0, 0.0], [16.0, 12.0, 6.0]);
        let fresh = crate::plate::slice_plate(&s, &p1).unwrap();
        let input = |id, p: &Plate| LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let (resume, resumed) = mpsc::channel();
        let resumed = Mutex::new(resumed);
        let first = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pause_first = first.clone();
        let e = LiveEngine::new(Arc::new(|_, job| { std::thread::spawn(job); }), Arc::new(move |event| {
            let pause = matches!(&event, LiveEvent::PartLayers { part: 1, .. }) && pause_first.swap(false, Ordering::Relaxed);
            let _ = tx.lock().unwrap().send(event);
            // A handshake, not a delay: the slider moves before this band's planner returns.
            if pause { resumed.lock().unwrap().recv().expect("slider moved"); }
        }), checkpoints());
        e.settle(1, input(1, &p0));
        settled(&rx, 1);
        idle(&e);
        first.store(true, Ordering::Relaxed);
        let before = e.part_work();
        let (z0, z1) = (2.0, 4.0);
        e.set_focus_z(Some(z0));
        e.settle(2, input(2, &p1));
        let revision = e.shared.state.lock().unwrap().revision;
        let mut cuts: Vec<Option<Arc<CutLayers>>> = vec![None; 2];
        let mut order = vec![Vec::new(); 2];
        let mut seen = vec![std::collections::BTreeSet::new(); 2];
        let mut emitted = [0u64; 2];
        let mut turns = Vec::new();
        let mut supports = [false; 2];
        let mut support_only = false;
        let mut moved = false;
        let r = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartCut { part, layers, .. } => cuts[part] = Some(layers),
                LiveEvent::PartLayers { part, layers, .. } => {
                    if part == 1 && !moved {
                        e.set_focus_z(Some(z1));
                        moved = true;
                        resume.send(()).unwrap();
                        assert_eq!(e.shared.state.lock().unwrap().revision, revision, "a focus move is not a new input");
                    }
                    emitted[part] += layers.len() as u64;
                    assert!(!supports.iter().any(|s| *s), "supports follow every dirty part's model layers");
                    for (i, _) in layers {
                        assert!(seen[part].insert(i), "part {part} layer {i} is planned only once");
                        order[part].push(i as usize);
                        turns.push(part);
                    }
                }
                LiveEvent::PartSupports { part, layers, .. } => {
                    for i in 0..2 {
                        let total = cuts[i].as_ref().expect("part cut").len() as u32;
                        assert!(seen[i].iter().copied().eq(0..total), "supports wait for every dirty part's model layers");
                    }
                    assert!(!supports[part], "one support pass per part");
                    supports[part] = true;
                    if part == 0 {
                        assert!(layers.iter().any(|(_, records)| !records.is_empty()), "the cap needs support");
                        let total = cuts[part].as_ref().unwrap().len() as u32;
                        support_only = layers.iter().any(|(i, records)| *i >= total && !records.is_empty());
                    }
                }
                LiveEvent::Settled { tag, revision: got, result, .. } => {
                    assert_eq!((tag, got), (2, revision), "the original settle completes");
                    break result.expect("a focus move never supersedes the settle");
                }
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert!(moved);
        assert_eq!(supports, [true; 2]);
        assert!(support_only, "normal supports have their own indices after the model");
        assert_eq!(&turns[..4], &[0, 1, 0, 1], "every part's focus precedes any part's next band, before and after the move");
        let rest = &turns[4..];
        assert!(matches!((rest.iter().position(|&p| p == 1), rest.iter().rposition(|&p| p == 0)), (Some(a), Some(b)) if a < b), "part 1 plans before part 0 is done: the parts take turns");
        let work = e.part_work();
        for part in 0..2 {
            let cut = cuts[part].as_ref().expect("part cut");
            let focus0 = cut.partition_point(|(z, _, _)| *z < z0);
            let focus1 = cut.partition_point(|(z, _, _)| *z < z1);
            assert_eq!(&order[part][..2], &[focus0, focus1], "the old focus, then the new, on part {part}");
            assert!(order[part][2] < focus1, "then down from the new focus on part {part}");
            let mut above = false;
            for &i in &order[part][2..] {
                if i > focus1 { above = true; }
                if i < focus1 { assert!(!above, "part {part} finishes below the new focus before going above it"); }
            }
            assert!(seen[part].iter().copied().eq(0..cut.len() as u32), "every layer of part {part} is planned");
            assert_eq!(work[part].0 - before[part].0, cut.len() as u64, "each dirty layer is traced once despite the reorder");
            assert_eq!(work[part].1 - before[part].1, emitted[part], "every final model emit counts once");
            assert_eq!(emitted[part], cut.len() as u64, "no second whole-part plan");
        }
        assert!(r.gcode == fresh.gcode, "the reordered settle differs from the fresh slice");
    }

    /// Editing one of two parts leaves the other's tracing and planning counters unchanged.
    #[test]
    fn an_edit_does_no_work_on_an_untouched_part() {
        let p0 = plate();
        let mut p1 = p0.clone();
        p1.parts[1].mesh = cube([200.0, 100.0, 0.0], [16.0, 12.0, 6.0]);
        let (e, rx) = engine();
        e.settle(1, input(&p0));
        settled(&rx, 1);
        let before = e.part_work();
        assert_eq!(before.len(), 2);
        assert!(before.iter().all(|&(traced, planned)| traced > 0 && planned > 0), "both parts did work on the first settle");
        e.set_focus_z(Some(3.0));
        let mut next = input(&p1);
        next.plate_id = 2;
        e.settle(2, next);
        let r = settled(&rx, 2);
        let after = e.part_work();
        assert_eq!(after.len(), 2);
        assert_eq!(after[0], before[0], "the untouched part traces and plans no layers");
        assert!(after[1].0 > before[1].0 && after[1].1 > before[1].1, "the edited part traces and plans layers");
        assert_eq!(after.iter().map(|w| w.0).sum::<u64>(), e.traced_count());
        assert!(r.gcode == crate::plate::slice_plate(&setup(), &p1).unwrap().gcode, "the edit settles to its fresh slice");
    }

    /// The part's layers kept and planned so far, for [`kept_some_since`].
    fn kept_and_planned(e: &LiveEngine, part: usize) -> (u64, u64) {
        (e.part_kept()[part].0, e.part_work()[part].1)
    }

    /// That the edit since `before` ([`kept_and_planned`]) kept layers of the part and planned
    /// fewer than `all`, what a fresh engine plans of it: a warm slice equal to a fresh one tests
    /// nothing when the warm engine kept none. (An edit that planned nothing kept them all.)
    #[track_caller]
    fn kept_some_since(e: &LiveEngine, part: usize, before: (u64, u64), all: u64, what: &str) {
        let ((kept, none), planned) = (e.part_kept().swap_remove(part), e.part_work()[part].1);
        let again = planned - before.1;
        assert!(again < all && (again == 0 || (kept > before.0 && none.is_empty())), "{what}: planned {again} of {all} layers, kept {} ({none})", kept - before.0);
    }

    /// An edit of an SDF part re-traces only the layers it reaches, and the
    /// settled slice is still the from-scratch slice of the edited part.
    #[test]
    fn sdf_edits_retrace_only_the_layers_they_reach() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        // A tall post (model Y up) with a blob near its top that moves.
        let shape = |y: f64| {
            let root = SdfNode::Combine {
                op: SdfOp::Union,
                blend: 0.5,
                of: vec![
                    SdfNode::Box { size: [8.0, 24.0, 8.0], radius: 0.0 },
                    SdfNode::Transform { at: [4.0, y, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Sphere { radius: 1.0 }) },
                ],
            };
            Arc::new(SdfShape { root, min: [-6.5, -12.5, -4.5], max: [6.5, 12.5, 4.5], materials: Vec::new() })
        };
        let place = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 12.0]];
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 24.0]));
        let plate_of = |y: f64| {
            let mut m = (*local).clone();
            m.translate([150.0, 120.0, 0.0]);
            let p = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: m, field_bounds: None, field_floor: None, ..Default::default() }] };
            let f = vec![Frame { local: local.clone(), offset: [150.0, 120.0, 0.0], field: Some(PartField::new(shape(y), place)) }];
            (p, f)
        };
        let (p0, f0) = plate_of(8.0);
        let (p1, f1) = plate_of(8.5);
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.4");
        let fresh1 = slice_frames(&s, &p1, &f1, &[], None).unwrap();
        let (e, rx) = engine();
        let input = |id: u64, p: &Plate, f: &[Frame]| {
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(f.to_vec()));
            i
        };
        e.settle(1, input(1, &p0, &f0));
        let _ = settled(&rx, 1);
        let all = e.traced_count();
        let before = kept_and_planned(&e, 0);
        e.settle(2, input(2, &p1, &f1));
        let r1 = settled(&rx, 2);
        let again = e.traced_count() - all;
        assert!(again > 0 && again * 2 < all, "{again} of {all} layers traced again");
        kept_some_since(&e, 0, before, before.1, "a blob moved");
        assert!(r1.gcode == fresh1.gcode, "the re-traced SDF slice differs from the fresh one");
    }

    /// An edit keeps the layers it doesn't reach and settles to a fresh engine's slice, with a
    /// painted field part's colours all on its one tool and with each on its own: its blob moved,
    /// then made another shape, then its paint moved, one after another in one engine.
    #[test]
    fn edits_keep_layers_and_settle_fresh_on_one_tool_and_on_a_tool_per_colour() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        // A 24 mm post (model Y up) with a blob near its top and a ball of paint low on its wall.
        let shape = |blob: SdfNode, y: f64| {
            let of = vec![SdfNode::Box { size: [8.0, 24.0, 8.0], radius: 0.0 }, SdfNode::Transform { at: [4.0, y, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(blob) }];
            Arc::new(SdfShape { root: SdfNode::Combine { op: SdfOp::Union, blend: 0.5, of }, min: [-6.5, -12.5, -4.5], max: [6.5, 12.5, 4.5], materials: Vec::new() })
        };
        let place = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 12.0]];
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 24.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.4");
        let (ball, block) = (|| SdfNode::Sphere { radius: 1.0 }, || SdfNode::Box { size: [2.0; 3], radius: 0.0 });
        let edits = [("its blob moved", shape(ball(), 8.5), 6.0), ("its blob another shape", shape(block(), 8.5), 6.0), ("its paint moved", shape(block(), 8.5), 7.0)];
        for (tools, tool_of_colour, printed) in [("one tool", 1, vec![0]), ("a tool per colour", 2, vec![0, 1])] {
            let input = |id: u64, shape: &Arc<SdfShape>, z: f64| {
                let mut paint = ball_paint([154.0, 120.0, z]);
                paint.colors[1].filament = Some(tool_of_colour);
                let part = Part { body_of: None, print: Vec::new(), print_mesh: None, paint: Some(paint), object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: mesh.clone(), field_bounds: None, field_floor: None, ..Default::default() };
                let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part] };
                let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(plate), Arc::new(Vec::new()));
                i.frames = Some(Arc::new(vec![Frame { local: local.clone(), offset: [150.0, 120.0, 0.0], field: Some(PartField::new(shape.clone(), place)) }]));
                i
            };
            let (e, rx) = engine();
            e.settle(1, input(1, &shape(ball(), 8.0), 6.0));
            let _ = settled(&rx, 1);
            for (k, (edit, shape, z)) in edits.iter().enumerate() {
                let what = format!("{tools}, {edit}");
                let (fresh, all) = {
                    let (e, rx) = engine();
                    e.settle(1, input(1, shape, *z));
                    (settled(&rx, 1), e.part_work()[0].1)
                };
                assert_eq!(fresh.stats.used, printed, "{what}: the tools it prints in");
                let before = kept_and_planned(&e, 0);
                let tag = k as u64 + 2;
                e.settle(tag, input(tag, shape, *z));
                let r = settled(&rx, tag);
                kept_some_since(&e, 0, before, all, &what);
                assert!(r.gcode == fresh.gcode, "{what}: the settled slice differs from a fresh engine's");
            }
        }
    }

    /// The engine offers an edited field the last field before anything reads its slopes, so the
    /// cells the edit leaves are the last field's own, not proven again.
    #[test]
    fn an_edited_field_in_the_engine_takes_the_cells_its_edit_leaves() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        // A tall post (model Y up) with a blob near its top that moves.
        let field = |y: f64| {
            let of = vec![SdfNode::Box { size: [8.0, 24.0, 8.0], radius: 0.0 }, SdfNode::Transform { at: [4.0, y, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Sphere { radius: 1.0 }) }];
            let shape = Arc::new(SdfShape { root: SdfNode::Combine { op: SdfOp::Union, blend: 0.5, of }, min: [-6.5, -12.5, -4.5], max: [6.5, 12.5, 4.5], materials: Vec::new() });
            PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 12.0]])
        };
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 24.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let part = Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() };
        let plate = Arc::new(Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part] });
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.4");
        let input = |id: u64, f: &PartField| {
            let mut i = LiveInput::ready(id, 1, s.clone(), plate.clone(), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(vec![Frame { local: local.clone(), offset: [150.0, 120.0, 0.0], field: Some(f.clone()) }]));
            i
        };
        let (a, b) = (field(8.0), field(8.5));
        let (e, rx) = engine();
        e.settle(1, input(1, &a));
        let _ = settled(&rx, 1);
        e.settle(2, input(2, &b));
        let _ = settled(&rx, 2);
        let cells = |f: &PartField| f.bands().cells.iter().flat_map(|band| band.of.iter().flatten().cloned()).collect::<Vec<_>>();
        let (was, now) = (cells(&a), cells(&b));
        assert!(!was.is_empty() && was.len() == now.len(), "{} and {} cells", was.len(), now.len());
        let taken = was.iter().zip(&now).filter(|(w, n)| Arc::ptr_eq(w, n)).count();
        assert!(taken > 0 && taken < now.len(), "the edit took {taken} of {} cells from the last field", now.len());
    }

    /// Paint by position for [`a_paint_edit_plans_only_the_layers_it_reaches`]: a ball of tool 2
    /// (printer mm) whose samples cap their distance at [`BALL_CAP`], so a moved ball changes
    /// the paint only within that of its old and new places.
    struct Ball {
        at: [f64; 3],
        r: f64,
    }

    const BALL_CAP: f64 = 1.0;

    impl fab_plate::PaintChange for Ball {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn changed(&self, old: &dyn fab_plate::PaintChange) -> Option<Vec<(f64, f64)>> {
            let old = old.as_any().downcast_ref::<Ball>()?;
            Some([self, old].iter().map(|b| (b.at[2] - b.r - BALL_CAP, b.at[2] + b.r + BALL_CAP)).collect())
        }
    }

    fn ball_paint(at: [f64; 3]) -> fab_plate::SpatialPaint {
        let ball = Arc::new(Ball { at, r: 2.0 });
        let b = ball.clone();
        let colour = |filament| fab_plate::paint::PaintColor { rgb: [1.0; 3], color: None, filament, nozzle: None };
        fab_plate::SpatialPaint {
            sample_at: Arc::new(move |q| {
                let d = ((q[0] - b.at[0]).powi(2) + (q[1] - b.at[1]).powi(2) + (q[2] - b.at[2]).powi(2)).sqrt() - b.r;
                fab_plate::PaintSample { slot: u8::from(d < 0.0), dist: d.abs().min(BALL_CAP), mix: None }
            }),
            support_block: None,
            support_enforce: None,
            no_trees: None,
            settings: Vec::new(),
            colors: vec![colour(None), colour(Some(2))],
            key: at.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ v.to_bits()).wrapping_mul(0x100_0000_01b3)) | 1,
            no_trees_key: 0,
            regions_key: 0,
            source: ball,
        }
    }

    /// A support block on a part reaches the live slice through the part's paint: its report says
    /// what it took, a moved block plans again, and a block gone is back to the plain plan.
    #[test]
    fn a_support_block_reaches_the_live_slice_and_its_report() {
        let told = |paint: Option<[[f64; 3]; 2]>, rev: u64, e: &LiveEngine, rx: &mpsc::Receiver<LiveEvent>| -> Vec<fab_printability::Issue> {
            let mut plate = plate();
            plate.parts.truncate(1);
            plate.parts[0].paint = paint.map(|b| {
                let mut p = ball_paint([0.0; 3]);
                let (lo, hi) = (b[0], b[1]);
                let at = Arc::new(move |q: [f64; 3]| (0..3).map(|k| (q[k] - (lo[k] + hi[k]) / 2.0).abs() - (hi[k] - lo[k]) / 2.0).fold(f64::MIN, f64::max));
                p.support_block = Some(fab_plate::SupportRegion { at, bounds: Some((lo, hi)) });
                p.key = lo.iter().chain(&hi).fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ v.to_bits()).wrapping_mul(0x100_0000_01b3)) | 1;
                p
            });
            let mut job = (*setup()).clone();
            job.process.values.set_str("enable_support", "1");
            job.process.values.set_str("support_type", "tree(auto)");
            e.settle(rev, LiveInput::ready(1, 1, job, Arc::new(plate), Arc::new(Vec::new())));
            loop {
                if let LiveEvent::Issues { revision, report, done, total } = rx.recv().expect("the checks finish") {
                    if done == total && revision == rev {
                        return report.issues.iter().filter(|i| i.kind == "support_blocked").cloned().inspect(|i| assert_eq!(i.severity, fab_printability::Severity::Warning)).collect();
                    }
                }
            }
        };
        let blocked = |paint, rev, e: &LiveEngine, rx: &mpsc::Receiver<LiveEvent>| -> f64 { told(paint, rev, e, rx).iter().map(|i| i.area_mm2).sum() };
        let (e, rx) = engine();
        let issues = told(Some([[100.0, 85.0, 7.5], [115.0, 115.0, 8.5]]), 1, &e, &rx);
        let half: f64 = issues.iter().map(|i| i.area_mm2).sum();
        assert!((230.0..270.0).contains(&half), "the half of the cap on x > 100 is told: {half} mm2");
        // Its footprint is that half where it stands on the plate (the cap is 88..112 in x and y),
        // and holds the spot it names.
        for i in &issues {
            let (lo, hi) = (i.footprint.min, i.footprint.max);
            let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|k| (a[k] - b[k]).abs() < 1.0);
            assert!(near(lo, [100.0, 88.0]) && near(hi, [112.0, 112.0]), "the blocked half's footprint: {lo:?} {hi:?}");
            assert!((0..2).all(|k| lo[k] <= i.at_mm[k] && i.at_mm[k] <= hi[k]), "{:?} in {lo:?} {hi:?}", i.at_mm);
        }
        let quarter = blocked(Some([[100.0, 100.0, 7.5], [115.0, 115.0, 8.5]]), 2, &e, &rx);
        assert!(quarter > 0.0 && quarter < 0.6 * half, "a moved block plans again: {quarter} against {half}");
        assert_eq!(blocked(None, 3, &e, &rx), 0.0, "without it nothing is told");
    }

    /// The bodies of one object that can't print as one, the cap painted by position (a ball of
    /// filament 2 in it) and the box by regions (its facets in filament 2), print apart: each
    /// slices on its own, and the slice's report says which object and why.
    #[test]
    fn bodies_painted_two_ways_print_apart_and_the_report_says_so() {
        let mut plate = plate();
        plate.parts[0].paint = Some(ball_paint([100.0, 100.0, 9.0]));
        for p in &mut plate.parts {
            p.body_of = Some("doll/doll".into());
        }
        let facets = vec![Vec::new(), vec!["8".to_string(); plate.parts[1].mesh.triangles.len()]];
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, (*setup()).clone(), Arc::new(plate), Arc::new(facets)));
        let mut layers = std::collections::BTreeMap::new();
        let issues = loop {
            match rx.recv().expect("the engine sends until the checks are done") {
                LiveEvent::PartRegions { part, total, .. } => {
                    layers.insert(part, total);
                }
                LiveEvent::Issues { report, done, total, .. } if done == total => break report.issues.clone(),
                _ => {}
            }
        };
        let apart: Vec<&fab_printability::Issue> = issues.iter().filter(|i| i.kind == "bodies_apart").collect();
        assert_eq!(apart.len(), 1, "{issues:?}");
        assert!(apart[0].message.starts_with("object doll/doll prints its bodies apart: cap paints by position and box by regions"), "{}", apart[0].message);
        assert_eq!((apart[0].object.as_deref(), apart[0].severity), (Some("cap"), fab_printability::Severity::Warning));
        assert!(layers.len() == 2 && layers.values().all(|&n| n > 0), "each body slices on its own: layers by part {layers:?}");
    }

    /// An edit of another part lands while the plate pass sends a painted layer, with one of
    /// that layer's regions sent. The pass keeps what it sent for the next revision of this
    /// content, which plans the layer again, whole, and settles to a fresh engine's slice.
    /// Returns how many times each of the layer's regions was sent.
    fn cut_between_a_layers_regions(painted: Part, frame: Frame) -> Vec<usize> {
        use std::collections::BTreeMap;
        use std::sync::atomic::{AtomicBool, AtomicU32};
        use std::sync::Barrier;
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.4");
        // A one-layer pad beside it is what the edit widens.
        let input = |id: u64, pad_width: f64| {
            let pad_local = cube([0.0, 0.0, 0.0], [pad_width, 8.0, 0.4]);
            let mut mesh = pad_local.clone();
            mesh.translate([100.0, 100.0, 0.0]);
            let pad = Part { paint: None, object: "pad".into(), name: "pad".into(), mesh, ..painted.clone() };
            let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![painted.clone(), pad] };
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(plate), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(vec![frame.clone(), Frame { local: Arc::new(pad_local), offset: [100.0, 100.0, 0.0], field: None }]));
            i
        };
        let fresh = {
            let (e, rx) = engine();
            e.settle(2, input(2, 9.0));
            settled(&rx, 2)
        };
        // The first layer of the part's plate pass waits for the edit, one region sent.
        let (sent, go) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
        let (cut, layer) = (AtomicBool::new(false), Arc::new(AtomicU32::new(u32::MAX)));
        let (e, rx) = engine_seeing({
            let (sent, go, layer) = (sent.clone(), go.clone(), layer.clone());
            move |ev| {
                let LiveEvent::PartLayers { pass: Pass::Window, part: 0, layers, .. } = ev else { return };
                if !cut.swap(true, Ordering::AcqRel) {
                    layer.store(layers[0].0, Ordering::Release);
                    sent.wait();
                    go.wait();
                }
            }
        });
        e.set_input(input(1, 8.0));
        sent.wait();
        e.settle(2, input(2, 9.0));
        go.wait();
        let layer = layer.load(Ordering::Acquire);
        let mut sends: BTreeMap<u32, usize> = BTreeMap::new();
        let r = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::Failed { error, .. } => panic!("the live slice failed: {error}"),
                LiveEvent::PartLayers { part: 0, region, layers, .. } if layers.iter().any(|l| l.0 == layer) => *sends.entry(region).or_default() += 1,
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                _ => {}
            }
        };
        assert!(r.gcode == fresh.gcode, "the settled slice differs from a fresh engine's");
        sends.into_values().collect()
    }

    /// Paint by position: one task makes all of a layer's regions, so the one sent before the
    /// edit is sent again with the other, both of one plan.
    #[test]
    fn an_edit_between_a_painted_layers_regions_settles_to_its_fresh_slice() {
        use makepad_csg_sdf::SdfNode;
        let shape = Arc::new(SdfShape { root: SdfNode::Box { size: [8.0, 12.0, 8.0], radius: 0.0 }, min: [-4.5, -6.5, -4.5], max: [4.5, 6.5, 4.5], materials: Vec::new() });
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 12.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let part = Part { body_of: None, print: Vec::new(), print_mesh: None, paint: Some(ball_paint([154.0, 120.0, 6.0])), object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() };
        let field = PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 6.0]]);
        assert_eq!(cut_between_a_layers_regions(part, Frame { local, offset: [150.0, 120.0, 0.0], field: Some(field) }), [2, 1]);
    }

    /// Region paint: a task per region, so a pass stops between them wherever it stops.
    #[test]
    fn an_edit_between_a_region_painted_layers_streams_settles_to_its_fresh_slice() {
        use makepad_csg_sdf::{SdfMaterial, SdfNode, SdfOp};
        let body = SdfNode::Box { size: [20.0, 6.0, 16.0], radius: 0.0 };
        let half = SdfNode::Transform { at: [5.0, 0.0, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: [10.0, 10.0, 20.0], radius: 0.0 }) };
        let painted = SdfNode::Material { slot: 1, within: None, of: Box::new(SdfNode::Combine { op: SdfOp::Intersection, blend: 0.0, of: vec![body.clone(), half] }) };
        let root = SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of: vec![painted, body] };
        let shape = Arc::new(SdfShape { root, min: [-10.5, -3.5, -8.5], max: [10.5, 3.5, 8.5], materials: vec![SdfMaterial::default(), SdfMaterial::default()] });
        let field = PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 3.0]]).with_states(vec![0, 1]);
        let local = Arc::new(cube([-10.0, -8.0, 0.0], [20.0, 16.0, 6.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let part = Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "block".into(), name: "block".into(), filament: 2, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() };
        assert_eq!(cut_between_a_layers_regions(part, Frame { local, offset: [150.0, 120.0, 0.0], field: Some(field) }).len(), 2, "both regions of the layer sent");
    }

    /// A paint edit on a field part painted by position: its contours are the last cut's, it
    /// plans again only the layers whose context the changed paint reaches (each in both
    /// tools), and it settles to a fresh engine's slice.
    #[test]
    fn a_paint_edit_plans_only_the_layers_it_reaches() {
        use makepad_csg_sdf::SdfNode;
        // A 48 mm post (model Y up) with a ball of tool 2 on its +X wall, moved up 1 mm.
        let shape = Arc::new(SdfShape { root: SdfNode::Box { size: [8.0, 48.0, 8.0], radius: 0.0 }, min: [-4.5, -24.5, -4.5], max: [4.5, 24.5, 4.5], materials: Vec::new() });
        let place = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 24.0]];
        let local = Arc::new(cube([-4.0, -4.0, 0.0], [8.0, 8.0, 48.0]));
        let mut mesh = (*local).clone();
        mesh.translate([150.0, 120.0, 0.0]);
        let plate_of = |z: f64| Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![Part { body_of: None, print: Vec::new(), print_mesh: None, paint: Some(ball_paint([154.0, 120.0, z])), object: "post".into(), name: "post".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: mesh.clone(), field_bounds: None, field_floor: None, ..Default::default() }] };
        let frames = vec![Frame { local: local.clone(), offset: [150.0, 120.0, 0.0], field: Some(PartField::new(shape, place)) }];
        let (p0, p1) = (plate_of(20.0), plate_of(21.0));
        let mut s = (*setup()).clone();
        s.process.values.set_str("layer_height", "0.4");
        let input = |id: u64, p: &Plate| {
            let mut i = LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
            i.frames = Some(Arc::new(frames.clone()));
            i
        };
        // the oracle: a fresh engine's slice of the edited plate (it and the batch slice
        // differ by a last E digit at a split point here, edit or none)
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, input(1, &p1));
            settled(&rx, 1)
        };
        assert_eq!(slice_frames(&s, &p1, &frames, &[], None).unwrap().stats.used, vec![0, 1], "both tools print");
        let (e, rx) = engine();
        e.settle(1, input(1, &p0));
        let _ = settled(&rx, 1);
        let (traced, planned) = (e.traced_count(), e.part_work()[0].1);
        let before = kept_and_planned(&e, 0);
        e.settle(2, input(2, &p1));
        let r = settled(&rx, 2);
        let again = e.part_work()[0].1 - planned;
        assert_eq!(e.traced_count(), traced, "a paint edit traces no contours");
        assert!(again > 0 && again * 2 < planned, "{again} of {planned} model layers planned again");
        kept_some_since(&e, 0, before, planned, "a ball of paint moved");
        assert!(r.gcode == fresh.gcode, "the settled slice after a paint edit differs from a fresh engine's");
    }

    /// A turned vase mesh: r(z) = 12 + 3 sin(z / 5) mm over z 0..`height` (48 segments, rings
    /// every 0.5 mm, both ends capped).
    pub(super) fn turned_vase(height: f64) -> PartMesh {
        let (s, k) = (48u32, (height / 0.5) as u32 + 1);
        let mut positions = Vec::new();
        for ring in 0..k {
            let z = ring as f64 * 0.5;
            let r = 12.0 + 3.0 * (z / 5.0).sin();
            for j in 0..s {
                let a = std::f64::consts::TAU * j as f64 / s as f64;
                positions.push([120.0 + r * a.cos(), 110.0 + r * a.sin(), z]);
            }
        }
        positions.push([120.0, 110.0, 0.0]);
        positions.push([120.0, 110.0, (k - 1) as f64 * 0.5]);
        let (bottom, top) = (k * s, k * s + 1);
        let mut triangles = Vec::new();
        for ring in 0..k - 1 {
            for j in 0..s {
                let (a, b) = (ring * s + j, ring * s + (j + 1) % s);
                triangles.push([a, b, b + s]);
                triangles.push([a, b + s, a + s]);
            }
        }
        for j in 0..s {
            triangles.push([bottom, (j + 1) % s, j]);
            triangles.push([top, (k - 1) * s + j, (k - 1) * s + (j + 1) % s]);
        }
        PartMesh { positions, triangles }
    }

    /// An edit of a mesh's vertices (its top fifth raised 3 mm: the same triangles) re-cuts
    /// only the planes the moved triangles span, plans again only the layers whose context
    /// they reach, and settles to the fresh slice.
    #[test]
    fn a_mesh_vertex_edit_recuts_and_plans_only_the_layers_it_reaches() {
        let part = Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "vase".into(), name: "vase".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: turned_vase(30.0), field_bounds: None, field_floor: None, ..Default::default() };
        let p0 = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part] };
        let mut p1 = p0.clone();
        for q in &mut p1.parts[0].mesh.positions {
            if q[2] > 24.0 {
                q[2] += 3.0;
            }
        }
        // From scratch as the engine slices it: on the one tool it prints in.
        let frames: Vec<Frame> = p1.parts.iter().map(|p| Frame { local: Arc::new(p.mesh.clone()), offset: [0.0; 3], field: None }).collect();
        let fresh = slice_frames(&setup(), &p1, &frames, &[], None).unwrap();
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, (*setup()).clone(), Arc::new(p0), Arc::new(Vec::new())));
        let _ = settled(&rx, 1);
        let (traced, planned) = (e.traced_count(), e.layers_computed());
        let before = kept_and_planned(&e, 0);
        e.settle(2, LiveInput::ready(2, 1, (*setup()).clone(), Arc::new(p1), Arc::new(Vec::new())));
        let r = settled(&rx, 2);
        let total = fresh.layers().len() as u64;
        kept_some_since(&e, 0, before, total, "a mesh's top raised");
        let (cut, again) = (e.traced_count() - traced, e.layers_computed() - planned);
        assert!(cut > 0 && cut * 2 < total, "{cut} of {total} layers cut again");
        assert!(again > 0 && again * 2 < total, "{again} of {total} layers planned again");
        assert!(r.gcode == fresh.gcode, "the settled slice after a mesh edit differs from the fresh one");    }

    /// An edit of a part with tree supports plans only the model layers it reached, as a plain
    /// part's does: the others are those its last plan was finished from (that plan's own layers
    /// hold its supports), and its supports are planned anew, of what the trees kept. The settled
    /// slice is a fresh engine's.
    #[test]
    fn an_edit_of_a_supported_part_plans_only_the_layers_it_reaches() {
        let part = |mesh| Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "cap".into(), name: "cap".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() };
        // A cap on a tall stem: the trees hold up its overhang, the edit raises its top.
        let cap = |height: f64| {
            let mut stem = cube([96.0, 96.0, 0.0], [8.0, 8.0, 20.0]);
            let cap = cube([88.0, 88.0, 20.0], [24.0, 24.0, height]);
            let b = stem.positions.len() as u32;
            stem.positions.extend(cap.positions);
            stem.triangles.extend(cap.triangles.iter().map(|t| [t[0] + b, t[1] + b, t[2] + b]));
            Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part(stem)] }
        };
        let (p0, p1) = (cap(3.0), cap(4.0));
        let s = trees("2");
        let input = |id: u64, p: &Plate| LiveInput::ready(id, 1, s.clone(), Arc::new(p.clone()), Arc::new(Vec::new()));
        // the oracle: a fresh engine's slice of the edited plate, and what its trees made
        let (fresh, grown) = {
            let (e, rx) = engine();
            e.settle(1, input(1, &p1));
            (settled(&rx, 1), e.tree_work()[0])
        };
        let (e, rx) = engine();
        e.settle(1, input(1, &p0));
        let _ = settled(&rx, 1);
        let (traced, planned, trees) = (e.traced_count(), e.part_work()[0].1, e.tree_work()[0]);
        e.settle(2, input(2, &p1));
        let r = settled(&rx, 2);
        let (cut, again) = (e.traced_count() - traced, e.part_work()[0].1 - planned);
        assert!(cut > 0 && cut * 2 < traced, "{cut} of {traced} layers cut again");
        assert!(again > 0 && again * 2 < planned, "{again} of {planned} model layers planned again");
        // the supports planned once anew from the new slices, of what the trees kept: the stages
        // up to the descent made again, each later one no more than a fresh plan makes of it
        let w = e.tree_work()[0];
        let made = [w.prepared - trees.prepared, w.stepped - trees.stepped, w.smoothed - trees.smoothed, w.drawn - trees.drawn, w.put - trees.put, w.printed - trees.printed];
        let fresh_made = [grown.prepared, grown.stepped, grown.smoothed, grown.drawn, grown.put, grown.printed];
        assert!(made[0] == 1 && made.iter().zip(&fresh_made).all(|(m, f)| m <= f), "the edit's trees made {made:?} afresh, a fresh plan's {fresh_made:?}");
        assert!(r.gcode == fresh.gcode, "the settled slice after an edit of a supported part differs from a fresh engine's");
        let (kept, none) = e.part_kept().swap_remove(0);
        assert!(kept > 0 && none.is_empty(), "the edit kept {kept} layers ({none})");
        // A wider cap moves the part's box in X: the infill is centred on it, so nothing is kept,
        // and the engine says why.
        let mut wider = cap(4.0);
        for q in &mut wider.parts[0].mesh.positions {
            if q[0] > 111.0 {
                q[0] += 1.0;
            }
        }
        e.settle(3, input(3, &wider));
        let _ = settled(&rx, 3);
        let (again, none) = e.part_kept().swap_remove(0);
        assert!(again == kept && none.starts_with("its XY box moved"), "kept {} more, {none:?}", again - kept);
    }

    /// A field part with a gentle domed top and the head known: the engine's
    /// settle plans the non-planar top (its planar layers leave out the cap
    /// clip) exactly as a fresh slice with the same head does, and the
    /// planar-only slice differs.
    #[test]
    fn a_field_part_with_a_nonplanar_top_settles_like_a_fresh_slice() {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let root = SdfNode::Combine {
            op: SdfOp::Intersection,
            blend: 0.0,
            of: vec![
                SdfNode::Box { size: [14.0, 7.0, 14.0], radius: 0.0 },
                SdfNode::Transform { at: [0.0, -24.5, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Sphere { radius: 28.0 }) },
            ],
        };
        let shape = Arc::new(SdfShape { root, min: [-7.5, -4.0, -7.5], max: [7.5, 4.0, 7.5], materials: Vec::new() });
        let field = PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 3.5]]);
        let local = Arc::new(cube([-7.0, -7.0, 0.0], [14.0, 14.0, 7.0]));
        let mut m = (*local).clone();
        m.translate([150.0, 120.0, 0.0]);
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "dome".into(), name: "dome".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh: m, field_bounds: None, field_floor: None, ..Default::default() }] };
        let frames = vec![Frame { local, offset: [150.0, 120.0, 0.0], field: Some(field) }];
        let mut on = (*setup()).clone();
        on.process.values.set_str("fab_nonplanar_top", "1");
        let head = makepad_fab_toolpath::np_test_head();
        let fresh = slice_frames(&on, &plate, &frames, &[], Some(&head)).unwrap();
        let planar = slice_frames(&on, &plate, &frames, &[], None).unwrap();
        assert!(fresh.gcode != planar.gcode, "the cap clip changes the planar layers");
        let (e, rx) = engine();
        let mut input = LiveInput::ready(1, 1, on.clone(), Arc::new(plate.clone()), Arc::new(Vec::new()));
        input.frames = Some(Arc::new(frames.clone()));
        input.np_head = Some(Arc::new(head));
        e.settle(1, input);
        let r = settled(&rx, 1);
        assert!(r.gcode == fresh.gcode, "the settled non-planar slice differs from the fresh one");
    }

    /// A settle shares the previous settle's per-layer timeline chunks for
    /// every layer that did not change: an edit high on the box keeps the
    /// lower layers' chunks.
    #[test]
    fn settles_share_unchanged_timeline_chunks() {
        let p0 = plate();
        let mut p1 = p0.clone();
        for q in &mut p1.parts[0].mesh.positions {
            if q[2] > 10.0 {
                q[2] += 1.0;
            }
        }
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, (*setup()).clone(), Arc::new(p0), Arc::new(Vec::new())));
        let a = settled(&rx, 1);
        e.settle(2, LiveInput::ready(2, 1, (*setup()).clone(), Arc::new(p1), Arc::new(Vec::new())));
        let b = settled(&rx, 2);
        let same: Vec<bool> = a.layers.chunks.iter().zip(&b.layers.chunks).map(|(x, y)| Arc::ptr_eq(x, y)).collect();
        let shared = same.iter().take_while(|s| **s).count();
        assert!(shared >= 10, "only {shared} leading chunks shared: {same:?}");
        assert!(shared < b.layers.chunks.len(), "the edited layers have new chunks");
        assert!((b.layers.total - b.timeline.total).abs() < 1e-6);
    }

    /// Copies of one part are planned once, and the plate still settles to
    /// its plain slice.
    #[test]
    fn copies_are_planned_once() {
        let mut plate = plate();
        let mut copy = plate.parts[1].clone();
        copy.mesh.translate([0.0, 60.0, 0.0]);
        copy.name = "box copy".into();
        plate.parts.push(copy);
        let fresh = crate::plate::slice_plate(&setup(), &plate).unwrap();
        let (e, rx) = engine();
        e.settle(3, input(&plate));
        let r = settled(&rx, 3);
        assert_eq!(e.parts_planned(), 2, "three parts, two of them copies");
        assert!(r.gcode == fresh.gcode, "the settled slice differs from the plain one");
    }

    /// A settle and then a transform, before the engine starts (forced with a
    /// spawn that only runs when told): the settle is the moved plate's,
    /// says so, and is exactly the slice of what it reports.
    #[test]
    fn a_transform_after_a_settle_is_in_that_settle() {
        let jobs: Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>> = Arc::new(Mutex::new(Vec::new()));
        let held = jobs.clone();
        let spawn: Spawn = Arc::new(move |_, job| held.lock().unwrap().push(job));
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let e = LiveEngine::new(spawn, sink, checkpoints());
        let plate = plate();
        e.settle(5, input(&plate));
        e.set_transform(1, translate(-12.5, 4.25));
        assert!(!jobs.lock().unwrap().is_empty(), "the driver was asked for");
        loop {
            let job = jobs.lock().unwrap().pop();
            let Some(job) = job else { break };
            job();
        }
        let r = settled(&rx, 5);
        assert!(r.transformed, "the settle says the plate moved");
        assert!((r.sliced[1].offset[0] + 12.5).abs() < 1e-6 && (r.sliced[1].offset[1] - 4.25).abs() < 1e-6, "{:?}", r.sliced[1].offset);
        let again = slice_frames(&setup(), &plate, &r.sliced, &[], None).unwrap();
        assert!(again.gcode == r.gcode, "the settle is not the slice of what it reports");
    }

    /// The plate's two filaments swapped between its nozzles (`nozzles` their diameters), the
    /// swapped slice checked against a fresh engine's: the parts planned and contour layers
    /// traced for it, the nozzles the cap's preview was sent on, and whether the sink was told
    /// the settings changed.
    fn swapped_between(nozzles: [&str; 2]) -> (u64, u64, std::collections::BTreeSet<u8>, bool) {
        let p = Arc::new(plate());
        let mapped = |map: Vec<u32>| {
            let mut s = (*setup()).clone();
            s.machine.values.set_vec("nozzle_diameter", nozzles.iter().map(|n| n.to_string()).collect());
            s.filament_map = map;
            s
        };
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, mapped(vec![1, 2]), p.clone(), Arc::new(Vec::new())));
        let first = settled(&rx, 1);
        let (planned, traced) = (e.parts_planned(), e.traced_count());
        e.settle(2, LiveInput::ready(1, 2, mapped(vec![2, 1]), p.clone(), Arc::new(Vec::new())));
        let (mut shown, mut told) = (std::collections::BTreeSet::new(), false);
        let swapped = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::Settings => told = true,
                LiveEvent::PartLayers { part: 0, layers, .. } => shown.extend(layers.iter().flat_map(|(_, p)| p.records().into_iter().map(|m| m.nozzle))),
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                _ => {}
            }
        };
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(1, 2, mapped(vec![2, 1]), p.clone(), Arc::new(Vec::new())));
            settled(&rx, 1)
        };
        assert!(swapped.gcode == fresh.gcode, "the swapped slice differs from a fresh engine's");
        assert!(swapped.gcode != first.gcode, "the swap reaches the G-code");
        (e.parts_planned() - planned, e.traced_count() - traced, shown, told)
    }

    /// Filaments moved between nozzles alike are the writer's alone: no contour is traced and
    /// no part planned again, the G-code is a fresh engine's, and the preview is sent again
    /// with each part on its new nozzle. Between nozzles unlike, the parts plan anew.
    #[test]
    fn a_filament_moved_to_a_nozzle_like_its_own_runs_only_the_writer() {
        let (planned, traced, shown, told) = swapped_between(["0.4", "0.4"]);
        assert_eq!((planned, traced), (0, 0), "nozzles alike: only the writer runs");
        assert!(told && shown == [1u8].into(), "the cap's preview is sent again on its new nozzle: {shown:?}, told {told}");
        let (planned, _, _, _) = swapped_between(["0.4", "0.6"]);
        assert_eq!(planned, 2, "each part plans anew on a nozzle unlike its own");
    }

    /// Support settings plan the supports again on the parts' slices as they are, one after
    /// another on one engine (a tree's branch diameter, then supports on the build plate only,
    /// then a branch angle): at each no contour is traced and no model layer planned, nothing the
    /// sink shows of the parts' layers is dropped or sent again (their contours keep their keys),
    /// the cap's supports, planned on its slices as they are (the cap's content key), are
    /// cleared, grow and are then replaced, and the G-code is a fresh engine's, with other trees
    /// than the step before. The cap has a ledge of its own under it: on the build plate only, the
    /// trees over the ledge go down to the bed instead.
    #[test]
    fn a_support_setting_plans_only_the_supports_again() {
        let mut p = plate();
        let ledge = cube([84.0, 88.0, 0.0], [10.0, 24.0, 3.0]);
        let cap = &mut p.parts[0].mesh;
        let b = cap.positions.len() as u32;
        cap.positions.extend(ledge.positions);
        cap.triangles.extend(ledge.triangles.iter().map(|t| t.map(|v| v + b)));
        let p = Arc::new(p);
        let supported = |settings: &[(&str, &str)]| {
            let mut s = trees("2");
            for &(key, value) in settings {
                s.process.values.set_str(key, value);
            }
            s
        };
        let steps: [&[(&str, &str)]; 4] = [
            &[("tree_support_branch_diameter_organic", "5")],
            &[("tree_support_branch_diameter_organic", "5"), ("support_on_build_plate_only", "1")],
            &[("tree_support_branch_diameter_organic", "5"), ("support_on_build_plate_only", "1"), ("tree_support_branch_angle_organic", "25")],
            &[("tree_support_branch_diameter_organic", "5"), ("support_on_build_plate_only", "1"), ("tree_support_branch_angle_organic", "25"), ("support_object_first_layer_gap", "1")],
        ];
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, supported(&[]), p.clone(), Arc::new(Vec::new())));
        let (mut cap, mut contours) = (None, None);
        let mut before = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartCut { part: 0, key, .. } => cap = Some(key),
                LiveEvent::Contours { parts, .. } => contours = Some(parts),
                LiveEvent::Settled { tag: 1, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        let (cap, contours) = (cap.expect("the cap's slices"), contours.expect("the parts' contours"));
        let (work, traced) = (e.part_work(), e.traced_count());
        for (step, settings) in steps.into_iter().enumerate() {
            let tag = step as u64 + 2;
            e.settle(tag, LiveInput::ready(1, tag, supported(settings), p.clone(), Arc::new(Vec::new())));
            let (mut told, mut layers_sent, mut cleared, mut grew, mut supports) = (false, 0, false, false, None);
            let again = loop {
                match rx.recv().expect("a settled slice") {
                    LiveEvent::Settings => told = true,
                    LiveEvent::PartCut { .. } | LiveEvent::PartRegions { .. } | LiveEvent::PartLayers { .. } => layers_sent += 1,
                    LiveEvent::Contours { parts, .. } => assert_eq!(parts, contours, "{settings:?}: the parts' contours are the first slice's"),
                    LiveEvent::PartSupports { part: 0, key, .. } if key != cap => panic!("{settings:?}: the cap's supports are planned on other slices ({key:x}, the cap's {cap:x})"),
                    LiveEvent::PartSupports { part: 0, layers, done: false, .. } if layers.is_empty() => {
                        assert!(!grew && supports.is_none(), "{settings:?}: the old supports are cleared before the new ones grow");
                        cleared = true;
                    }
                    LiveEvent::PartSupports { part: 0, done: false, .. } => {
                        assert!(cleared && supports.is_none(), "{settings:?}: the new trees grow once the old are cleared, before their plan ends");
                        grew = true;
                    }
                    LiveEvent::PartSupports { part: 0, layers, done: true, .. } => supports = Some(layers),
                    LiveEvent::Settled { tag: t, result, .. } if t == tag => break result.expect("sliced"),
                    LiveEvent::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            };
            let fresh = {
                let (e, rx) = engine();
                e.settle(1, LiveInput::ready(1, tag, supported(settings), p.clone(), Arc::new(Vec::new())));
                settled(&rx, 1)
            };
            assert!(again.gcode == fresh.gcode, "{settings:?}: the replanned supports differ from a fresh engine's");
            assert!(again.gcode != before.gcode, "{settings:?}: the setting changes the trees");
            assert_eq!((e.part_work(), e.traced_count()), (work.clone(), traced), "{settings:?}: no contour traced, no model layer planned");
            assert!(!told && layers_sent == 0, "{settings:?}: the parts' layers stay as shown: told {told}, {layers_sent} layer events");
            assert!(cleared && grew, "{settings:?}: the cap's old supports are cleared and the new grow: cleared {cleared}, grew {grew}");
            assert!(supports.is_some_and(|l| l.iter().any(|(_, r)| !r.is_empty())), "{settings:?}: the cap's new supports are shown");
            before = again;
        }
    }

    /// The cap beside a smaller cap on its own stem, of other content (another size), so each
    /// plans on its own.
    fn two_caps() -> Plate {
        let mut plate = plate();
        let mut stem = cube([150.0, 96.0, 0.0], [6.0, 6.0, 8.0]);
        let cap = cube([142.0, 88.0, 8.0], [22.0, 22.0, 3.0]);
        let b = stem.positions.len() as u32;
        stem.positions.extend(cap.positions);
        stem.triangles.extend(cap.triangles.iter().map(|t| t.map(|v| v + b)));
        plate.parts[1].mesh = stem;
        plate.parts[1].name = "small cap".into();
        plate
    }

    /// A part's own support setting (a branch diameter on the cap alone; the trees the user
    /// deletes on a part are one too) plans that part's supports again and nothing else: no
    /// contour traced and no model layer planned, the small cap's supports neither planned nor
    /// sent again, and the G-code a fresh engine's, with the cap's other trees.
    #[test]
    fn a_parts_own_support_setting_plans_only_its_supports() {
        let p = two_caps();
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, trees("2"), Arc::new(p.clone()), Arc::new(Vec::new())));
        let first = settled(&rx, 1);
        let (work, traced, planned) = (e.part_work(), e.traced_count(), e.parts_planned());
        let mut own = p.clone();
        own.parts[0].print = vec![("tree_support_branch_diameter_organic".into(), "5".into())];
        e.settle(2, LiveInput::ready(2, 1, trees("2"), Arc::new(own.clone()), Arc::new(Vec::new())));
        let mut supports = Vec::new();
        let again = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartCut { part, .. } | LiveEvent::PartRegions { part, .. } | LiveEvent::PartLayers { part, .. } => panic!("part {part}'s layers are sent again"),
                LiveEvent::PartSupports { part, done: true, .. } => supports.push(part),
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert_eq!(supports, [0], "only the cap's supports go out again");
        assert_eq!((e.part_work(), e.traced_count()), (work, traced), "no contour traced, no model layer planned");
        assert_eq!(e.parts_planned(), planned + 1, "the cap's supports alone are planned again");
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(2, 1, trees("2"), Arc::new(own), Arc::new(Vec::new())));
            settled(&rx, 1)
        };
        assert!(again.gcode == fresh.gcode, "the replanned cap differs from a fresh engine's");
        assert!(again.gcode != first.gcode, "the cap's own branch diameter changes its trees");
    }

    /// Paint of a no-trees box alone (printer mm), as `m.no_trees(m.box(..))` gives it: the
    /// part's own colour everywhere.
    pub(super) struct NoTreesBox;

    impl fab_plate::PaintChange for NoTreesBox {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn changed(&self, _: &dyn fab_plate::PaintChange) -> Option<Vec<(f64, f64)>> {
            Some(Vec::new())
        }
    }

    fn no_trees_paint(lo: [f64; 3], hi: [f64; 3]) -> fab_plate::SpatialPaint {
        let at = move |q: [f64; 3]| (0..3).map(|k| (lo[k] - q[k]).max(q[k] - hi[k])).fold(f64::MIN, f64::max);
        fab_plate::SpatialPaint {
            sample_at: Arc::new(|_| fab_plate::PaintSample { slot: 0, dist: 1e9, mix: None }),
            support_block: None,
            support_enforce: None,
            no_trees: Some(fab_plate::SupportRegion { at: Arc::new(at), bounds: Some((lo, hi)) }),
            settings: Vec::new(),
            colors: vec![fab_plate::paint::PaintColor { rgb: [1.0; 3], color: None, filament: None, nozzle: None }],
            key: 0,
            no_trees_key: lo.iter().chain(&hi).fold(0x6e6f_7472_6565_7321u64, |h, v| (h ^ v.to_bits()).wrapping_mul(0x100_0000_01b3)) | 1,
            regions_key: 0,
            source: Arc::new(NoTreesBox),
        }
    }

    /// A no-trees area on the cap (`m.no_trees`, under its +x side) plans that part's supports
    /// again and nothing else, as its own support setting does: no contour traced and no model
    /// layer planned or sent, the small cap's supports neither planned nor sent again, and the
    /// G-code a fresh engine's, with the cap's trees round the area.
    #[test]
    fn a_no_trees_area_plans_only_its_parts_supports() {
        let p = two_caps();
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, trees("2"), Arc::new(p.clone()), Arc::new(Vec::new())));
        let first = settled(&rx, 1);
        let (work, traced, planned) = (e.part_work(), e.traced_count(), e.parts_planned());
        let mut kept = p.clone();
        kept.parts[0].paint = Some(no_trees_paint([104.5, 90.0, 0.0], [112.0, 110.0, 4.0]));
        e.settle(2, LiveInput::ready(2, 1, trees("2"), Arc::new(kept.clone()), Arc::new(Vec::new())));
        let mut supports = Vec::new();
        let again = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartCut { part, .. } | LiveEvent::PartRegions { part, .. } | LiveEvent::PartLayers { part, .. } => panic!("part {part}'s layers are sent again"),
                LiveEvent::PartSupports { part, done: true, .. } => supports.push(part),
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert_eq!(supports, [0], "only the cap's supports go out again");
        assert_eq!((e.part_work(), e.traced_count()), (work, traced), "no contour traced, no model layer planned");
        assert_eq!(e.parts_planned(), planned + 1, "the cap's supports alone are planned again");
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(2, 1, trees("2"), Arc::new(kept), Arc::new(Vec::new())));
            settled(&rx, 1)
        };
        assert!(again.gcode == fresh.gcode, "the replanned cap differs from a fresh engine's");
        assert!(again.gcode != first.gcode, "the area moves the cap's trees");
    }

    /// A tree deleted on the cap (its tips, the part's own setting) goes from the view at once:
    /// the layers it stood on are sent without it before the plan ends, and nothing of the cap's
    /// supports clears or grows meanwhile; the plan then sends them whole, once, grown without
    /// it (its tips are no tree's, every other tip still is), and the slice is a fresh engine's.
    /// The part's trees plan from what they kept of the last plan, and an undo is exact too.
    #[test]
    fn a_deleted_tree_goes_from_the_view_at_once() {
        let p = plate();
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, trees("2"), Arc::new(p.clone()), Arc::new(Vec::new())));
        let (mut shapes, mut shown, mut told) = (None, None, Vec::new());
        let first = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartTrees { part: 0, trees, .. } => {
                    // As the descent grows them, then as the planner places them (moved off where
                    // the descent left them): a branch is picked while they grow and while their
                    // lines are laid.
                    assert!(shown.is_none(), "the cap's trees go out ahead of its supports' lines");
                    told.push(trees.iter().any(|t| t.discs.iter().any(|d| d.at != d.from)));
                    shapes = Some(trees);
                }
                LiveEvent::PartSupports { part: 0, layers, done: true, .. } => shown = Some(records_of_layers(&layers)),
                LiveEvent::Settled { tag: 1, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        let (shapes, shown) = (shapes.expect("the cap's trees"), shown.expect("the cap's supports"));
        assert!(told.len() > 1 && !told[0] && told[told.len() - 1], "the cap's trees go out as the descent grows them, then placed: {told:?}");
        assert!(shapes.len() > 1 && shapes.iter().all(|t| !t.tips.is_empty() && !t.discs.is_empty()), "the cap stands on trees, each grown from tips: {}", shapes.len());
        let tree = shapes.iter().max_by_key(|t| t.discs.len()).expect("a tree").clone();
        let mut dropped = p.clone();
        dropped.parts[0].print = vec![(DROPPED_TIPS.into(), makepad_fab_toolpath::dropped_text(&tree.tips))];
        e.settle(2, LiveInput::ready(2, 1, trees("2"), Arc::new(dropped.clone()), Arc::new(Vec::new())));
        let (mut early, mut whole, mut grown) = (Vec::new(), 0, None);
        let again = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartTrees { part: 0, trees, .. } => {
                    assert!(whole == 0 && grown.is_none(), "the trees grown again go out once, ahead of the plan's lines");
                    grown = Some(trees);
                }
                LiveEvent::PartCut { part, .. } | LiveEvent::PartRegions { part, .. } | LiveEvent::PartLayers { part, .. } => panic!("part {part}'s layers are sent again"),
                LiveEvent::PartSupports { part: 0, layers, done: false, .. } => {
                    assert!(whole == 0 && !layers.is_empty(), "nothing clears, before the plan ends");
                    early.push(records_of_layers(&layers));
                }
                LiveEvent::PartSupports { part: 0, done: true, .. } => whole += 1,
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert_eq!((early.len(), whole), (1, 1), "the tree goes at once, nothing grows, the plan is sent once");
        let shown: std::collections::BTreeMap<u32, Vec<MoveRecord>> = shown.into_iter().collect();
        for (layer, left) in &early[0] {
            let before = shown.get(layer).map_or(0, Vec::len);
            assert!(left.len() < before, "layer {layer}: {} of {before} records left", left.len());
            for d in tree.discs.iter().filter(|d| d.layer == *layer) {
                let on = |r: &&MoveRecord| ((r.p0[0] + r.p1[0]) / 2.0 - d.at[0]).hypot((r.p0[1] + r.p1[1]) / 2.0 - d.at[1]) <= d.r + r.width / 2.0;
                assert!(!left.iter().any(|r| on(&r)), "layer {layer}: nothing left on the tree");
            }
        }
        assert!(early[0].iter().any(|(l, _)| tree.discs.iter().any(|d| d.layer == *l)), "the tree's own layers go");
        let tips = |trees: &[TreeShape]| {
            let mut tips: Vec<[f64; 3]> = trees.iter().flat_map(|t| t.tips.iter().copied()).collect();
            tips.sort_by(|a, b| a.partial_cmp(b).expect("tips are numbers"));
            tips
        };
        let left: Vec<[f64; 3]> = tips(&shapes).into_iter().filter(|t| !tree.tips.contains(t)).collect();
        assert_eq!(tips(&grown.expect("the trees grown again")), left, "the deleted tree's tips are no tree's, and every other tip still is");
        assert!(again.gcode != first.gcode, "the trees print without it");
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(2, 1, trees("2"), Arc::new(dropped), Arc::new(Vec::new())));
            settled(&rx, 1)
        };
        assert!(again.gcode == fresh.gcode, "the slice is a fresh engine's");
        // Undone: the tree grows again from what the part's trees kept, as it first did.
        e.settle(3, LiveInput::ready(3, 1, trees("2"), Arc::new(p), Arc::new(Vec::new())));
        assert!(settled(&rx, 3).gcode == first.gcode, "undone, the slice is the first one again");
    }

    /// Trees deleted while the cap's trees grow go from the view at once, and nothing of the cap's
    /// supports clears: one as the descent has grown it so far, then one as placed, none of its
    /// lines laid. Each time the trees left go out first, then every layer the tree showed on, as
    /// it showed but for the tree's rings and its tips'. The plan grows on from there and ends a
    /// fresh engine's, its trees too.
    #[test]
    fn trees_deleted_as_they_grow_go_from_the_view_and_nothing_clears() {
        type Layers = std::collections::BTreeMap<u32, Vec<MoveRecord>>;
        // The cap's supports as the view has them, and how many trees were deleted; held where a
        // tree is deleted: first at the trees as the descent has them, then at them as placed
        // (moved off where the descent left them).
        let (held, at_trees) = mpsc::channel::<(Arc<[TreeShape]>, Layers)>();
        let (go, hold) = mpsc::channel::<()>();
        let (view, held, hold) = (Mutex::new((Layers::new(), 0)), Mutex::new(held), Mutex::new(hold));
        let (e, rx) = engine_seeing(move |ev| match ev {
            LiveEvent::PartSupports { part: 0, layers, done, .. } => {
                let mut v = view.lock().unwrap();
                if *done || layers.is_empty() {
                    v.0.clear();
                }
                v.0.extend(records_of_layers(layers));
            }
            LiveEvent::PartTrees { part: 0, trees, .. } => {
                let shown = {
                    let mut v = view.lock().unwrap();
                    let due = match v.1 {
                        0 => !trees.is_empty(),
                        1 => trees.iter().any(|t| t.discs.iter().any(|d| d.at != d.from)),
                        _ => false,
                    };
                    if !due {
                        return;
                    }
                    v.1 += 1;
                    v.0.clone()
                };
                held.lock().unwrap().send((trees.clone(), shown)).expect("the test waits for the trees");
                hold.lock().unwrap().recv().expect("the test lets the plan go on");
            }
            _ => {}
        });
        // A layer's paths as the view draws them: each run of moves end to end, by its bounds'
        // centre.
        let centres = |records: &[MoveRecord]| -> Vec<[f32; 2]> {
            records.chunk_by(|a, b| a.p1 == b.p0).map(|run| {
                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                for p in run.iter().flat_map(|r| [r.p0, r.p1]) {
                    for k in 0..2 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]
            }).collect()
        };
        let at = |a: [f32; 2], b: [f32; 2], d: f32| (a[0] - b[0]).hypot(a[1] - b[1]) <= d;
        let tip_on = |t: &TreeShape, k: usize| (t.discs[t.tip_discs[k] as usize].layer, [t.tips[k][0] as f32, t.tips[k][1] as f32]);
        // A tree in the view as it grew: its rings, where the descent left its branches, and its
        // tips' on their layers; and the roofs over its tips, up from them.
        let ring = |t: &TreeShape, l: u32, c: [f32; 2]| t.discs.iter().any(|d| d.layer == l && at(d.from, c, 0.01)) || (0..t.tips.len()).map(|k| tip_on(t, k)).any(|(on, p)| on == l && at(p, c, 0.01));
        let its = |t: &TreeShape, l: u32, c: [f32; 2]| ring(t, l, c) || (0..t.tips.len()).map(|k| tip_on(t, k)).any(|(on, p)| on <= l && at(p, c, 0.01));
        let tips = |trees: &[TreeShape]| {
            let mut tips: Vec<[f64; 3]> = trees.iter().flat_map(|t| t.tips.iter().copied()).collect();
            tips.sort_by(|a, b| a.partial_cmp(b).expect("tips are numbers"));
            tips
        };
        let p = plate();
        e.settle(1, LiveInput::ready(1, 1, trees("2"), Arc::new(p.clone()), Arc::new(Vec::new())));
        // Each delete: the trees it was picked from, the tree and the view then.
        let (mut deleted, mut dropped, mut gone) = (Vec::new(), p, Vec::new());
        for revision in [2, 3] {
            let (grown, shown) = at_trees.recv_timeout(std::time::Duration::from_secs(120)).expect("the cap's trees");
            // The biggest tree the view shows: a ring where the descent left one of its branches.
            let seen: std::collections::BTreeMap<u32, Vec<[f32; 2]>> = shown.iter().map(|(l, r)| (*l, centres(r))).collect();
            let shows = |t: &&TreeShape| t.discs.iter().any(|d| seen.get(&d.layer).is_some_and(|cs| cs.iter().any(|&c| at(d.from, c, 0.01))));
            let tree = grown.iter().filter(shows).max_by_key(|t| t.discs.len()).expect("a tree in view").clone();
            gone.extend(tree.tips.iter().copied());
            dropped.parts[0].print = vec![(DROPPED_TIPS.into(), makepad_fab_toolpath::dropped_text(&gone))];
            e.settle(revision, LiveInput::ready(revision, 1, trees("2"), Arc::new(dropped.clone()), Arc::new(Vec::new())));
            deleted.push((grown, tree, shown));
            go.send(()).expect("the plan waits");
        }
        // After each delete: the trees told, and the first layers sent.
        let (mut after, mut whole, mut on) = ([(Vec::new(), None), (Vec::new(), None)], 0, 0);
        let again = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartTrees { part: 0, trees, .. } if on < 2 && Arc::ptr_eq(&trees, &deleted[on].0) => on += 1,
                LiveEvent::PartTrees { part: 0, trees, .. } if on > 0 => {
                    assert!(!trees.is_empty() && whole == 0, "the cap's trees never clear, and go out ahead of its whole supports");
                    after[on - 1].0.push(trees);
                }
                LiveEvent::PartSupports { part: 0, layers, done: false, .. } if on > 0 => {
                    assert!(!layers.is_empty() && whole == 0, "nothing of the cap's supports clears");
                    assert!(!after[on - 1].0.is_empty(), "the trees left go out first");
                    if after[on - 1].1.is_none() {
                        after[on - 1].1 = Some(records_of_layers(&layers));
                    }
                }
                LiveEvent::PartSupports { part: 0, done: true, .. } => whole += 1,
                LiveEvent::Settled { tag: 3, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert_eq!((on, whole), (2, 1), "both trees deleted as they grew, the plan's supports go out whole once");
        for ((grown, tree, shown), (told, first)) in deleted.iter().zip(&after) {
            let first: Layers = first.clone().expect("the layers the tree showed on").into_iter().collect();
            for (l, was) in shown {
                let was = centres(was);
                let Some(left) = first.get(l).map(|r| centres(r)) else {
                    assert!(!was.iter().any(|&c| ring(tree, *l, c)), "layer {l}: the tree's rings go at once");
                    continue;
                };
                assert!(!left.iter().any(|&c| ring(tree, *l, c)), "layer {l}: nothing of the tree shows");
                for &c in was.iter().filter(|&&c| !its(tree, *l, c)) {
                    assert!(left.iter().any(|&k| at(k, c, 1e-3)), "layer {l}: all else that showed still shows ({c:?})");
                }
            }
            let left: Vec<[f64; 3]> = tips(grown).into_iter().filter(|t| !tree.tips.contains(t)).collect();
            assert_eq!(tips(&told[0]), left, "the trees left go out at once");
        }
        let (fresh, trees_fresh) = {
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(3, 1, trees("2"), Arc::new(dropped), Arc::new(Vec::new())));
            let mut grown = None;
            loop {
                match rx.recv().expect("a settled slice") {
                    LiveEvent::PartTrees { part: 0, trees, .. } => grown = Some(trees),
                    LiveEvent::Settled { tag: 1, result, .. } => break (result.expect("sliced"), grown.expect("the cap's trees")),
                    LiveEvent::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
        };
        assert_eq!(tips(after[1].0.last().expect("the trees grown on")), tips(&trees_fresh), "the trees are a fresh engine's");
        assert!(again.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    /// A tree deleted on the cap: its toolpaths and its settled slice go out before the trees'
    /// report (their rules check and hold measure), and Print waits for it: the sliced checks,
    /// which Print waits for, are under way from the settled slice on and end only once the
    /// report is in, and it is what a plan that measures it first tells.
    #[test]
    fn a_deleted_trees_toolpaths_go_out_before_their_report_and_print_waits_for_it() {
        // As each went out, by revision: the toolpaths, and whether the cap's report was in.
        let seen: Arc<Mutex<(Option<Arc<PlatePaths>>, Vec<(&'static str, u64, bool)>)>> = Arc::default();
        let at = seen.clone();
        let (e, rx) = engine_seeing(move |ev| {
            let mut at = at.lock().unwrap();
            match ev {
                LiveEvent::Toolpaths { revision, toolpaths, .. } => {
                    let told = toolpaths.plans()[0].0.skeleton.told().is_some();
                    at.0 = Some(toolpaths.clone());
                    at.1.push(("toolpaths", *revision, told));
                }
                LiveEvent::Settled { revision, .. } => {
                    let told = at.0.as_ref().is_some_and(|t| t.plans()[0].0.skeleton.told().is_some());
                    at.1.push(("settled", *revision, told));
                }
                // The sliced checks once the slice settled: under way, or whole.
                LiveEvent::Issues { revision, done, total, .. } if at.1.iter().any(|s| s.0 == "settled" && s.1 == *revision) => {
                    let told = at.0.as_ref().is_some_and(|t| t.plans()[0].0.skeleton.told().is_some());
                    at.1.push((if done < total { "checking" } else { "checked" }, *revision, told));
                }
                _ => {}
            }
        });
        // The background (the report's measure, the sliced checks) held while the deleted tree's
        // slice settles.
        let held: Arc<Mutex<Option<Vec<Box<dyn FnOnce() + Send>>>>> = Arc::default();
        let hold = held.clone();
        e.set_background(Arc::new(move |_, job| match hold.lock().unwrap().as_mut() {
            Some(waiting) => waiting.push(job),
            None => {
                std::thread::spawn(job);
            }
        }));
        let p = plate();
        e.settle(1, LiveInput::ready(1, 1, trees("2"), Arc::new(p.clone()), Arc::new(Vec::new())));
        // The cap's trees as placed: the last it is sent.
        let mut shapes = None;
        let shapes = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartTrees { part: 0, trees, .. } => shapes = Some(trees),
                LiveEvent::Settled { tag: 1, result, .. } => break result.map(|_| shapes.expect("the cap's trees")).expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        let tree = shapes.iter().max_by_key(|t| t.discs.len()).expect("a tree").clone();
        let mut dropped = p;
        dropped.parts[0].print = vec![(DROPPED_TIPS.into(), makepad_fab_toolpath::dropped_text(&tree.tips))];
        let input = LiveInput::ready(2, 1, trees("2"), Arc::new(dropped), Arc::new(Vec::new()));
        *held.lock().unwrap() = Some(Vec::new());
        e.settle(2, input.clone());
        let revision = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::Settled { tag: 2, revision, result, .. } => break result.map(|_| revision).expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        let waiting = held.lock().unwrap().take().unwrap_or_default();
        for job in waiting {
            std::thread::spawn(job);
        }
        loop {
            match rx.recv().expect("the sliced checks") {
                LiveEvent::Issues { revision: r, done, total, .. } if r == revision && done == total => break,
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        idle(&e);
        let (paths, seen) = std::mem::take(&mut *seen.lock().unwrap());
        let order: Vec<(&str, bool)> = seen.into_iter().filter(|s| s.1 == revision).map(|s| (s.0, s.2)).collect();
        assert_eq!(order[..3], [("toolpaths", false), ("settled", false), ("checking", false)], "the toolpaths and the settled slice before the report, the checks under way from it: {order:?}");
        assert_eq!(order.last(), Some(&("checked", true)), "Print after it: {order:?}");
        let told = paths.expect("the toolpaths").plans()[0].0.skeleton.told().expect("the report");
        let first = plan_input_supports(par::Ctl::default(), &input).expect("the plate plans");
        assert!(first[0].report.is_none() && told.hold.is_some(), "a plan that measures first has told it");
        assert_eq!(format!("{told:?}"), format!("{:?}", first[0].skeleton), "the report is a plan's that measures it first");
    }

    /// Background checks wait behind every slice, so while slices keep the workers a settle's
    /// checks stay queued. Those of a revision a newer one superseded give way as the newer's are
    /// queued, and let go of their slice: the queue holds the latest revision's slice, not one per
    /// settle. The newer revision's checks still run whole.
    #[test]
    fn a_superseded_revisions_queued_checks_let_go_of_its_slice() {
        let (e, rx) = engine();
        let held: Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>> = Arc::default();
        let hold = held.clone();
        e.set_background(Arc::new(move |_, job| hold.lock().unwrap().push(job)));
        // The plate's box alone: a short slice.
        let mut p = plate();
        p.parts.remove(0);
        e.settle(1, input(&p));
        let first = Arc::downgrade(&settled(&rx, 1));
        idle(&e);
        assert!(first.upgrade().is_some(), "revision 1's checks are queued with its slice");
        p.parts[0].mesh = cube([200.0, 100.0, 0.0], [15.0, 12.0, 9.0]);
        e.settle(2, input(&p));
        let revision = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::Settled { tag: 2, revision, result, .. } => break result.map(|_| revision).expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert!(first.upgrade().is_none(), "the superseded revision's queued checks let go of its slice");
        let jobs = std::mem::take(&mut *held.lock().unwrap());
        for job in jobs {
            job();
        }
        loop {
            match rx.recv().expect("the newer revision's sliced checks") {
                LiveEvent::Issues { revision: r, done, total, .. } if r == revision && done == total => break,
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    }

    /// The cap's tree supports, a branch diameter of `branch_diameter`.
    fn trees(branch_diameter: &str) -> JobSetup {
        let mut s = (*setup()).clone();
        s.process.values.set_str("enable_support", "1");
        s.process.values.set_str("support_type", "tree(auto)");
        s.process.values.set_str("tree_support_branch_diameter_organic", branch_diameter);
        s
    }

    /// The view is shown the trees as they grow, before their plan ends: what the planner has
    /// made of some layers, which the whole plan then replaces.
    #[test]
    fn the_trees_show_as_they_grow() {
        let (e, rx) = engine();
        e.settle(1, LiveInput::ready(1, 1, trees("2"), Arc::new(plate()), Arc::new(Vec::new())));
        let mut grown = 0;
        loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartSupports { part: 0, layers, done: false, .. } => grown += layers.iter().filter(|(_, r)| !r.is_empty()).count(),
                LiveEvent::PartSupports { part: 0, layers, done: true, .. } => {
                    assert!(grown > 0, "the trees showed before their plan ended");
                    assert!(layers.iter().any(|(_, r)| !r.is_empty()), "the whole plan replaces them");
                }
                LiveEvent::Settled { tag: 1, result, .. } => break assert!(result.is_ok()),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
        idle(&e);
    }

    /// An edit while the trees plan cuts their plan short: what grew of them goes from the view
    /// at once, only the new plan's supports are sent whole, and the slice is a fresh engine's.
    #[test]
    fn an_edit_while_the_trees_plan_cuts_it_short() {
        // The planner's thread waits on the cap's first growth until the edit is in.
        let (grew, first) = mpsc::channel::<()>();
        let (go, wait) = mpsc::channel::<()>();
        let held = Mutex::new(Some((grew, wait)));
        let (e, rx) = engine_seeing(move |ev| {
            if matches!(ev, LiveEvent::PartSupports { part: 0, done: false, layers, .. } if !layers.is_empty()) {
                if let Some((grew, wait)) = held.lock().unwrap().take() {
                    grew.send(()).unwrap();
                    wait.recv().expect("the edit is in");
                }
            }
        });
        let p = Arc::new(plate());
        e.set_input(LiveInput::ready(1, 1, trees("2"), p.clone(), Arc::new(Vec::new())));
        first.recv().expect("the trees grow");
        e.settle(2, LiveInput::ready(1, 2, trees("5"), p.clone(), Arc::new(Vec::new())));
        go.send(()).unwrap();
        let (mut cleared, mut whole) = (false, 0);
        let r = loop {
            match rx.recv().expect("a settled slice") {
                LiveEvent::PartSupports { part: 0, done: false, layers, .. } if layers.is_empty() => cleared = true,
                LiveEvent::PartSupports { part: 0, done: true, .. } => {
                    assert!(cleared, "what grew goes before the new plan's supports");
                    whole += 1;
                }
                LiveEvent::Settled { tag: 2, result, .. } => break result.expect("sliced"),
                LiveEvent::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        };
        idle(&e);
        assert!(cleared, "what grew went from the view");
        assert_eq!(whole, 1, "the cut plan sends no supports whole");
        let fresh = {
            let (e, rx) = engine();
            e.settle(1, LiveInput::ready(1, 2, trees("5"), p.clone(), Arc::new(Vec::new())));
            settled(&rx, 1)
        };
        assert!(r.gcode == fresh.gcode, "the edited slice is a fresh engine's");
    }

    /// A 6 mm post under a 20 mm cap 2 mm thick, the cap's underside on trees, as a field part on
    /// the bed, with a ball `ball` mm round inside the post, which no slice shows, a knob `knob`
    /// mm round on the post's side `y` mm over the bed, and its box `grow` mm wider round it than
    /// the solid, as a proof of its extent may leave it.
    fn capped_post_at(ball: f64, grow: f64, knob: f64, y: f64) -> LiveInput {
        field_part(capped_post_solids(20.0, ball, knob, y), grow)
    }

    /// [`capped_post_at`] under a cap 12 mm wide, the knob low on the post, 2 mm over the bed:
    /// fewer trees, still planning long enough for an edit to come while they plan.
    fn narrow_capped_post(ball: f64, grow: f64, knob: f64) -> LiveInput {
        field_part(capped_post_solids(12.0, ball, knob, 2.0), grow)
    }

    /// The solids of [`capped_post_at`] under a cap `cap` mm wide.
    fn capped_post_solids(cap: f64, ball: f64, knob: f64, y: f64) -> Vec<makepad_csg_sdf::SdfNode> {
        use makepad_csg_sdf::SdfNode;
        let block = |at: [f64; 3], size: [f64; 3]| placed(at, [0.0; 3], SdfNode::Box { size, radius: 0.0 });
        let mut of = vec![block([0.0, 4.0, 0.0], [6.0, 8.0, 6.0]), block([0.0, 9.0, 0.0], [cap, 2.0, cap])];
        if ball > 0.0 {
            of.push(placed([0.0, 4.0, 0.0], [0.0; 3], SdfNode::Sphere { radius: ball }));
        }
        if knob > 0.0 {
            of.push(placed([3.0, y, 0.0], [0.0; 3], SdfNode::Sphere { radius: knob }));
        }
        of
    }

    /// The post of [`capped_post_at`] on a block 6 mm high, under a cap 2 mm thick standing 3 mm out
    /// past one side of the block, as a field part on the bed, with a knob `knob` mm round on that
    /// side 1.5 mm over the bed: the trees of the cap over the block stand on it, and those past
    /// its side on the bed, by the knob.
    fn ledged_post(knob: f64) -> LiveInput {
        use makepad_csg_sdf::SdfNode;
        let block = |at: [f64; 3], size: [f64; 3]| placed(at, [0.0; 3], SdfNode::Box { size, radius: 0.0 });
        let mut of = vec![block([-1.75, 3.0, 0.0], [15.5, 6.0, 19.0]), block([0.0, 4.0, 0.0], [6.0, 8.0, 6.0]), block([1.5, 9.0, 0.0], [15.0, 2.0, 12.0])];
        if knob > 0.0 {
            of.push(placed([6.0, 1.5, 0.0], [0.0; 3], SdfNode::Sphere { radius: knob }));
        }
        field_part(of, 0.0)
    }

    /// A post under a 20 mm cap 2 mm thick, the cap's underside on trees, as a field part on the
    /// bed 40 mm high in layers of 0.4 mm, with a knob `low` mm round on the post's side 7 mm over
    /// the bed and one `high` mm round 33 mm over it, blended with the post and leaning and turned
    /// with it: an edit of the two reaches layers far apart.
    fn two_knobs(low: f64, high: f64) -> LiveInput {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let block = |at: [f64; 3], size: [f64; 3]| placed(at, [0.0; 3], SdfNode::Box { size, radius: 0.0 });
        let knob = |y: f64, radius: f64| placed([3.0, y, 0.0], [0.0; 3], SdfNode::Sphere { radius });
        let post = SdfNode::Combine { op: SdfOp::Union, blend: 0.3, of: vec![block([0.0, 19.0, 0.0], [6.0, 38.0, 6.0]), knob(7.0, low), knob(33.0, high)] };
        let mut s = trees("2");
        s.process.values.set_str("layer_height", "0.4");
        field_part_set(s, vec![placed([0.0; 3], [6.0, 35.0, 0.0], post), block([0.0, 39.0, 0.0], [20.0, 2.0, 20.0])], 0.0, 40.0)
    }

    /// `of` united as a field part on the bed, in a 20 mm box 10 mm high, the cap's underside on
    /// trees, its box `grow` mm wider round it than the solid, as a proof of its extent may leave
    /// it.
    fn field_part(of: Vec<makepad_csg_sdf::SdfNode>, grow: f64) -> LiveInput {
        field_part_set(trees("2"), of, grow, 10.0)
    }

    /// [`field_part`] under job `s`, `height` mm high.
    fn field_part_set(s: JobSetup, of: Vec<makepad_csg_sdf::SdfNode>, grow: f64, height: f64) -> LiveInput {
        use makepad_csg_sdf::{SdfNode, SdfOp};
        let shape = Arc::new(SdfShape { root: SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of }, min: [-10.5, -0.5, -10.5], max: [10.5, height + 0.5, 10.5], materials: Vec::new() });
        // Model Y up, (x, y, z) to the frame's (x, -z, y); its box in the frame as the layout put it.
        let field = PartField::new(shape, [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.0]]).with_bounds(Some(([-10.0 - grow, -10.0 - grow, 0.0], [10.0 + grow, 10.0 + grow, height])));
        let (local, at) = (cube([-10.0, -10.0, 0.0], [20.0, 20.0, height]), [150.0, 120.0, 0.0]);
        let mut mesh = local.clone();
        mesh.translate(at);
        let part = Part { body_of: None, print: Vec::new(), print_mesh: None, paint: None, object: "cap".into(), name: "cap".into(), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() };
        let mut input = LiveInput::ready(1, 1, s, Arc::new(Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part] }), Arc::new(Vec::new()));
        input.frames = Some(Arc::new(vec![Frame { local: Arc::new(local), offset: at, field: Some(field) }]));
        input
    }

    /// `first` sliced, then `edit`, and while the trees plan for it (waiting at the first of them
    /// the view is shown) `then`: what the part's trees made afresh by `first`'s slice and by
    /// `then`'s, the plans made after `first`'s, `then`'s slice and a fresh engine's, and what the
    /// fresh engine's trees made.
    fn edits_in_a_row(first: LiveInput, edit: LiveInput, then: impl Fn() -> LiveInput) -> (makepad_fab_toolpath::tree::Work, makepad_fab_toolpath::tree::Work, u64, Arc<Settled>, Arc<Settled>, makepad_fab_toolpath::tree::Work) {
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (shown, first_shown) = mpsc::channel::<()>();
        let (go, wait) = mpsc::channel::<()>();
        let gate = Mutex::new(Some((shown, wait)));
        let a = armed.clone();
        let (e, rx) = engine_seeing(move |ev| {
            if a.load(Ordering::Acquire) && matches!(ev, LiveEvent::PartSupports { part: 0, done: false, layers, .. } if !layers.is_empty()) {
                if let Some((shown, wait)) = gate.lock().unwrap().take() {
                    shown.send(()).unwrap();
                    wait.recv().expect("the next edit is in");
                }
            }
        });
        e.settle(1, first);
        settled(&rx, 1);
        let (before, planned) = (e.tree_work()[0], e.parts_planned());
        armed.store(true, Ordering::Release);
        e.set_input(edit);
        first_shown.recv().expect("the trees show for the edit");
        e.settle(2, then());
        go.send(()).unwrap();
        let r = settled(&rx, 2);
        idle(&e);
        let (fresh, made) = {
            let (e, rx) = engine();
            e.settle(1, then());
            (settled(&rx, 1), e.tree_work()[0])
        };
        (before, e.tree_work()[0], e.parts_planned() - planned, r, fresh, made)
    }

    /// Two edits in a row inside a field part, which leave its slices and its box as they were,
    /// the second while the trees plan for the first: the plan the second cuts short keeps what
    /// the trees kept, and neither makes anything of them afresh. The slice is a fresh engine's.
    #[test]
    fn a_plan_an_edit_cuts_short_keeps_what_the_trees_kept() {
        let (before, after, plans, r, fresh, _) = edits_in_a_row(narrow_capped_post(0.0, 0.0, 0.0), narrow_capped_post(1.0, 0.0, 0.0), || narrow_capped_post(1.5, 0.0, 0.0));
        assert!(before.prepared == 1 && before.stepped > 0 && before.drawn > 0 && before.printed > 0, "the first plan makes the trees: {before:?}");
        assert_eq!(plans, 1, "the first edit's plan is cut short");
        assert_eq!(after, before, "neither edit's plan makes anything of the trees afresh");
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    /// Two edits in a row that move only a field part's box (a proof of its extent that changed,
    /// its slices the same), the second while the trees plan for the first: the bed the box leaves
    /// the part holds its trees, so neither plan makes anything of them afresh. The slice is a
    /// fresh engine's, and byte for byte the slice before the edits: the box moved alone changes
    /// nothing a fresh engine prints.
    #[test]
    fn edits_that_move_only_a_parts_box_take_its_trees_as_they_were() {
        let (before, after, plans, r, fresh, _) = edits_in_a_row(narrow_capped_post(0.0, 0.0, 0.0), narrow_capped_post(0.0, 1.0, 0.0), || narrow_capped_post(0.0, 2.5, 0.0));
        assert!(before.prepared == 1 && before.drawn > 0 && before.printed > 0, "the first plan makes the trees: {before:?}");
        assert_eq!(plans, 1, "the first edit's plan is cut short");
        assert_eq!(after, before, "neither edit's plan makes anything of the trees afresh");
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
        let unmoved = {
            let (e, rx) = engine();
            e.settle(1, narrow_capped_post(0.0, 0.0, 0.0));
            settled(&rx, 1)
        };
        assert!(fresh.gcode == unmoved.gcode, "the slice before the box moved, byte for byte");
    }

    /// Two edits in a row that grow a knob low on the post's side, the second while the trees plan
    /// for the first: the part's slices change round the knob alone. The plan the second cuts
    /// short leaves the volumes as they were, and the second's takes their layers off the knob's
    /// reach, building fewer than half the volume layers the first plan built, the layers of the
    /// overhangs' passes the knob left, working on fewer than half the layers the first plan
    /// worked on, and the steps of the descent that read only volume layers it took, making fewer
    /// than half the steps the first plan made. The slice is a fresh engine's.
    #[test]
    fn an_edit_in_a_band_takes_the_volumes_it_left() {
        let (before, after, plans, r, fresh, _) = edits_in_a_row(narrow_capped_post(0.0, 0.0, 0.0), narrow_capped_post(0.0, 0.0, 0.6), || narrow_capped_post(0.0, 0.0, 0.9));
        assert!(before.prepared == 1 && before.built > 0 && before.faced > 0 && before.locked > 0, "the first plan builds the volumes: {before:?}");
        assert_eq!(plans, 1, "the first edit's plan is cut short");
        let again = after.built - before.built;
        assert!(after.prepared == 2 && again > 0 && again * 2 < before.built, "the trees made once more, {again} volume layers built against the first plan's {}: {after:?}", before.built);
        let faced = after.faced - before.faced;
        assert!(faced > 0 && faced * 2 < before.faced, "{faced} layers of the overhangs worked on against the first plan's {}: {after:?}", before.faced);
        let locked = after.locked - before.locked;
        assert!(locked > 0 && locked * 2 < before.locked, "{locked} layers of the keeps made against the first plan's {}: {after:?}", before.locked);
        let stepped = after.stepped - before.stepped;
        assert!(stepped > 0 && stepped * 2 < before.stepped, "{stepped} steps made against the first plan's {}: {after:?}", before.stepped);
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    /// The same two edits with the knob 1 mm under the cap, at the top of the trees, where nearly
    /// every step reads a volume layer the knob changed and every element under those is new: the
    /// plan the second cuts short makes no more steps afresh than a fresh engine's plan, and the
    /// slice is a fresh engine's.
    #[test]
    fn an_edit_at_the_top_of_the_trees_slices_as_a_fresh_engine() {
        let at = |knob: f64| capped_post_at(0.0, 0.0, knob, 7.0);
        let (before, after, plans, r, fresh, made) = edits_in_a_row(at(0.0), at(0.6), || at(0.9));
        assert_eq!(plans, 1, "the first edit's plan is cut short");
        let stepped = after.stepped - before.stepped;
        assert!(stepped <= made.stepped, "{stepped} steps made against a fresh engine's {}: {after:?}", made.stepped);
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    #[test]
    fn a_local_edit_shares_the_layers_it_did_not_plan() {
        use makepad_csg_sdf::SdfNode;
        let part = |radius| {
            let mut s = (*setup()).clone();
            s.process.values.set_str("enable_support", "0");
            s.process.values.set_str("layer_height", "0.4");
            field_part_set(s, vec![
                placed([0.0, 12.0, 0.0], [0.0; 3], SdfNode::Box { size: [6.0, 24.0, 6.0], radius: 0.0 }),
                placed([3.0, 3.0, 0.0], [0.0; 3], SdfNode::Sphere { radius }),
            ], 0.0, 24.0)
        };
        let (e, rx) = engine();
        e.settle(1, part(1.8));
        settled(&rx, 1);
        let before = kept_and_planned(&e, 0);
        e.settle(2, part(1.4));
        let edited = settled(&rx, 2);
        let after = kept_and_planned(&e, 0);
        assert!(after.0 > before.0 && after.1 > before.1, "the edit keeps and plans layers");
        {
            let c = e.shared.caches.lock().unwrap();
            assert_eq!(c.plans.len(), 2, "both successive plans are held");
            let (last, new) = (&c.plans[0].1, &c.plans[1].1);
            assert_eq!(last.layers.len(), new.layers.len(), "the edit preserves layer heights");
            let (mut shared, mut changed) = (0, 0);
            for ((z, h, layer), (old_z, old_h, old)) in new.layers.iter().zip(&last.layers) {
                assert_eq!((z, h), (old_z, old_h), "compare layers at the same height");
                if *z >= 16.0 {
                    assert!(!layer.islands.is_empty(), "the untouched layer at {z} has islands");
                    assert_eq!(layer.islands.len(), old.islands.len(), "untouched island count at {z}");
                    for (i, (island, previous)) in layer.islands.iter().zip(&old.islands).enumerate() {
                        assert!(Arc::ptr_eq(island, previous), "untouched island {i} at {z} must be shared");
                    }
                    assert!(Arc::ptr_eq(&layer.slices, &old.slices), "untouched slices at {z} must be shared");
                    shared += 1;
                } else if (1.2..=4.8).contains(z) && (layer.islands.len() != old.islands.len() || layer.islands.iter().zip(&old.islands).any(|(i, previous)| !Arc::ptr_eq(i, previous))) {
                    changed += 1;
                }
            }
            assert!(shared >= 16, "many untouched layers share their islands and slices: {shared}");
            assert!(changed > 0, "layers inside the edit have newly planned islands");
        }
        let (fresh, rx) = engine();
        fresh.settle(1, part(1.4));
        assert!(edited.gcode == settled(&rx, 1).gcode, "the edited plan's G-code equals a fresh engine's byte for byte");
    }

    /// An edit of the low knob on a post with trees under both: what the trees print the same, far
    /// from it, the new plan holds by pointer, the last plan's. Near it the plan is its own, and
    /// the slice is a fresh engine's.
    #[test]
    fn a_local_edit_shares_the_supports_it_did_not_print_again() {
        use makepad_fab_toolpath::Role;
        let (e, rx) = engine();
        e.settle(1, two_knobs(1.0, 1.0));
        settled(&rx, 1);
        e.settle(2, two_knobs(1.4, 1.0));
        let edited = settled(&rx, 2);
        {
            let c = e.shared.caches.lock().unwrap();
            let (last, new) = (&c.plans[0].1, &c.plans[1].1);
            assert_eq!(last.layers.len(), new.layers.len(), "the edit keeps the heights");
            let support = |l: &ObjectLayer| l.islands.iter().filter(|i| i.fills.iter().any(|p| matches!(p.role, Role::Support | Role::SupportInterface))).cloned().collect::<Vec<_>>();
            let (mut shared, mut changed) = (0, 0);
            for ((_, _, layer), (_, _, old)) in new.layers.iter().zip(&last.layers) {
                let (now, was) = (support(layer), support(old));
                if !now.is_empty() {
                    let same = now.len() == was.len() && now.iter().zip(&was).all(|(a, b)| Arc::ptr_eq(a, b));
                    (shared, changed) = (shared + same as usize, changed + !same as usize);
                }
            }
            assert!(shared >= 20 && changed > 0, "of the layers with support, {shared} are the last plan's and {changed} its own");
        }
        let (fresh, rx) = engine();
        fresh.settle(1, two_knobs(1.4, 1.0));
        assert!(edited.gcode == settled(&rx, 1).gcode, "the slice is a fresh engine's");
    }

    /// What a plate keeps stops at its count of entries, and at its bytes, in which what entries
    /// share counts once; what the plate uses and the plate before used stays whatever it weighs.
    #[test]
    fn the_kept_entries_stop_at_their_count_and_their_bytes() {
        // An entry: its key, and what it holds as (address, bytes).
        let keys = |v: &Vec<((u64, u64), Vec<(usize, usize)>)>| v.iter().map(|e| e.0 .0).collect::<Vec<_>>();
        let weigh = |e: &Vec<(usize, usize)>, seen: &mut HashSet<usize>| e.iter().filter(|(at, _)| seen.insert(*at)).map(|(_, bytes)| bytes).sum::<usize>();
        let entry = |key: u64, holds: Vec<(usize, usize)>| ((key, 0u64), holds);
        // The bound as the engine applies it: what `kept_of` says no to goes.
        fn bound_to_plate(v: &mut Vec<((u64, u64), Vec<(usize, usize)>)>, _: &str, current: &[u64], before: &[u64], settings: &[u64], weigh: impl Fn(&Vec<(usize, usize)>, &mut HashSet<usize>) -> usize) {
            let (keep, _) = kept_of(v, current, before, settings, weigh);
            let mut keep = keep.into_iter();
            v.retain(|_| keep.next().expect("an answer for each entry"));
        }
        // By count: the newest stay.
        let mut v: Vec<_> = (0..KEPT_STATES as u64 + 5).map(|k| entry(k, Vec::new())).collect();
        bound_to_plate(&mut v, "entries", &[], &[], &[0], weigh);
        assert_eq!(keys(&v), (5..KEPT_STATES as u64 + 5).collect::<Vec<_>>(), "the newest of them");
        // Heavy ones: the newest while they fit, then none older, though a light one would.
        let half = KEPT_BYTES / 2;
        let mut v = vec![entry(0, vec![(1, 1)]), entry(1, vec![(2, half)]), entry(2, vec![(3, half)]), entry(3, vec![(4, half)])];
        bound_to_plate(&mut v, "entries", &[], &[], &[0], weigh);
        assert_eq!(keys(&v), [2, 3], "what fits, from the newest");
        // What they share counts once: all of them hold one layer of half the bound.
        let mut v: Vec<_> = (0..KEPT_STATES as u64).map(|k| entry(k, vec![(1, half), (100 + k as usize, 1)])).collect();
        bound_to_plate(&mut v, "entries", &[], &[], &[0], weigh);
        assert_eq!(v.len(), KEPT_STATES, "the shared layer, counted once, fits");
        // What the plate uses and the plate before used stays, and what it holds costs the others
        // nothing.
        let mut v = vec![entry(0, vec![(1, 2 * KEPT_BYTES)]), entry(1, vec![(9, 2 * KEPT_BYTES)]), entry(2, vec![(1, 2 * KEPT_BYTES), (2, half)]), entry(3, vec![(4, 2 * KEPT_BYTES)])];
        bound_to_plate(&mut v, "entries", &[3], &[0], &[0], weigh);
        assert_eq!(keys(&v), [0, 2, 3], "the plate's two stay; an old entry sharing them fits, a heavy one does not");
        // Another settings' entry is an old one, under the same bounds.
        let mut v = vec![((0, 1), vec![(1, 2 * KEPT_BYTES)]), ((0, 0), vec![(2, 2 * KEPT_BYTES)])];
        bound_to_plate(&mut v, "entries", &[0], &[], &[0], weigh);
        assert_eq!(v.iter().map(|e| e.0).collect::<Vec<_>>(), [(0, 0)], "the plate's settings only");
    }

    /// Knobs far apart on a post, edited by turns and the edits taken back as undo takes them. The
    /// first steps back find their cuts and plans. The next finds none, and is told from the last
    /// shape traced, which differs at both knobs: it traces no more than one edit of each did and
    /// keeps the plan's layers elsewhere. So does an edit right after a step back, which differs
    /// from that shape at both knobs too. Each slices as a fresh engine.
    #[test]
    fn edits_far_apart_taken_back_leave_the_layers_between_them() {
        let fresh = |low: f64, high: f64| {
            let (e, rx) = engine();
            e.settle(1, two_knobs(low, high));
            settled(&rx, 1)
        };
        let (e, rx) = engine();
        let tag = std::cell::Cell::new(0);
        let go = |low: f64, high: f64| {
            tag.set(tag.get() + 1);
            e.settle(tag.get(), two_knobs(low, high));
            settled(&rx, tag.get())
        };
        go(1.8, 1.8);
        let (all, all_planned) = (e.traced_count(), e.part_work()[0].1);
        go(1.4, 1.8);
        let low_alone = e.traced_count() - all;
        go(1.4, 1.4);
        let high_alone = e.traced_count() - all - low_alone;
        assert!(low_alone > 0 && high_alone > 0 && (low_alone + high_alone) * 3 < all * 2, "one edit of each traced {low_alone} and {high_alone} of {all} layers");
        go(1.0, 1.4);
        go(1.0, 1.0);
        let (traced, before) = (e.traced_count(), kept_and_planned(&e, 0));
        for (low, high) in [(1.0, 1.4), (1.4, 1.4)] {
            let r = go(low, high);
            assert_eq!((e.traced_count(), kept_and_planned(&e, 0)), (traced, before), "a step back to ({low}, {high}) finds its cut and plan");
            assert!(r.gcode == fresh(low, high).gcode, "the step back to ({low}, {high}) slices as a fresh engine");
        }
        // Past those, where the bound let go of the two oldest as a bigger part's would: from
        // (1.0, 1.0), the shape last traced.
        {
            let mut c = e.shared.caches.lock().unwrap();
            let (cuts, plans) = (c.cuts.len().min(2), c.plans.len().min(2));
            c.cuts.drain(..cuts);
            c.plans.drain(..plans);
            let _ = follow_plans(&mut c, &e.shared.estimates);
        }
        let r = go(1.4, 1.8);
        let again = e.traced_count() - traced;
        assert!(again > 0 && again <= low_alone + high_alone, "{again} layers traced for two changes, one edit of each traced {low_alone} and {high_alone}");
        kept_some_since(&e, 0, before, all_planned, "the step back past those");
        assert!(r.gcode == fresh(1.4, 1.8).gcode, "the step that traces slices as a fresh engine");
        // A step forward finds its cut, and an edit after it is told from (1.4, 1.8).
        let r = go(1.4, 1.4);
        assert_eq!(e.traced_count(), traced + again, "the step forward finds its cut");
        assert!(r.gcode == fresh(1.4, 1.4).gcode, "the step forward slices as a fresh engine");
        let before = kept_and_planned(&e, 0);
        let r = go(1.2, 1.4);
        let edited = e.traced_count() - traced - again;
        assert!(edited > 0 && edited <= low_alone + high_alone, "{edited} layers traced for an edit after a step back, one edit of each traced {low_alone} and {high_alone}");
        kept_some_since(&e, 0, before, all_planned, "the edit after a step back");
        assert!(r.gcode == fresh(1.2, 1.4).gcode, "the edit after a step back slices as a fresh engine");
    }

    /// Two edits in a row of both knobs of [`two_knobs`], the second while the trees plan for the
    /// first: the plan the second cuts short leaves it no more to make than a fresh engine's plan,
    /// and the slice is a fresh engine's.
    #[test]
    fn edits_of_two_far_knobs_in_a_row_slice_as_a_fresh_engine() {
        let (before, after, plans, r, fresh, made) = edits_in_a_row(two_knobs(1.0, 1.0), two_knobs(1.4, 1.4), || two_knobs(1.8, 1.8));
        assert_eq!(plans, 1, "the first edit's plan is cut short");
        let (stepped, drawn) = (after.stepped - before.stepped, after.drawn - before.drawn);
        assert!(stepped <= made.stepped && drawn <= made.drawn, "{stepped} steps and {drawn} drawn against a fresh engine's {} and {}: {after:?}", made.stepped, made.drawn);
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    /// A white ball 6 mm round on the bed, a field part (a blend), its underside on trees, with a
    /// black rod `rod` mm round through it front to back, as the app's live input of it: built by
    /// an evaluator whose job puts white on tool 1 and black on tool 2, or (`mapped_after`) built
    /// before the job's tools were known and mapped onto them after, as the app maps the plate on
    /// the bed when they come.
    fn painted_ball(rod: f64, mapped_after: bool) -> LiveInput {
        use fab_model::eval::{Evaluator, Mapped};
        let source = format!("use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nlet white = Material{{albedo: [0.95 0.95 0.95] name: \"White\"}}\nlet black = Material{{albedo: [0.02 0.02 0.02] name: \"Black\"}}\nlet ball = m.blend([m.sphere({{radius: 6mm at: [0 6mm 0]}}) m.sphere({{radius: 3mm at: [0 6mm 0]}})], 1mm)\nobject(ball)\nm.fill(ball, white)\nm.fill(m.ellipsoid({{radii: [{rod}mm {rod}mm 300mm] at: [0 6mm 0]}}), black)\n");
        let tools = Arc::new(Mapped { inks: Default::default(), tools: [("White".to_string(), (1, 0)), ("Black".to_string(), (2, 1))].into() });
        let mut e = Evaluator::new(fab_plate::machine::Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        if !mapped_after {
            e.mapped = tools.clone();
        }
        let mut ev = fab_model::FabModel::with_script("ball", "ball.cad.splash", &source).evaluate(&mut e, None).unwrap_or_else(|f| panic!("{f}")).1;
        if mapped_after {
            ev.set_mapped(tools);
        }
        let frames: Vec<Frame> = ev.frames.iter().zip(&ev.fields).map(|(f, pf)| {
            let field = pf.as_ref().and_then(|pf| PartField::placed(pf.shape.clone(), pf.to_part).map(|f| f.with_bounds(pf.bounds.map(|b| (b.min, b.max)))));
            Frame { local: f.local.clone(), offset: f.offset, field }
        }).collect();
        assert!(frames.iter().all(|f| f.field.is_some()), "a field part");
        let mut s = trees("2");
        s.process.values.set_str("layer_height", "0.4");
        let mut input = LiveInput::ready(1, 1, s, Arc::new(ev.plate.printable()), Arc::new(Vec::new()));
        input.frames = Some(Arc::new(frames));
        input.machine = ev.machine.clone();
        input
    }

    /// A painted part's first plan as the app makes it, from a build before the job's tools were
    /// known with its colours mapped onto them after; an edit of its paint; and the step back,
    /// which builds the first part again with the tools known. Its paint keys as the first's did,
    /// so the step back finds the first cut and plan: it traces and plans nothing, makes nothing
    /// of the trees afresh and slices as the first did. Taken while the trees plan for the edit,
    /// it plans nothing either, and the slice is a fresh engine's.
    #[test]
    fn a_step_back_to_a_paint_mapped_after_its_build_finds_its_plan() {
        let key = |i: &LiveInput| i.plate.parts[0].paint.as_ref().map(|p| p.key);
        assert_eq!(key(&painted_ball(2.0, true)), key(&painted_ball(2.0, false)), "the paint keys alike mapped after its build and as it is built");
        let (e, rx) = engine();
        e.settle(1, painted_ball(2.0, true));
        let first = settled(&rx, 1);
        e.settle(2, painted_ball(3.0, false));
        settled(&rx, 2);
        let work = |e: &LiveEngine| (e.traced_count(), e.part_work(), e.parts_planned(), e.tree_work());
        let edited = work(&e);
        e.settle(3, painted_ball(2.0, false));
        let back = settled(&rx, 3);
        assert_eq!(work(&e), edited, "the step back finds the first cut and plan: it traces, plans and makes nothing of the trees afresh");
        assert!(back.gcode == first.gcode, "the step back slices as the first did");
        let (_, _, plans, r, fresh, _) = edits_in_a_row(painted_ball(2.0, true), painted_ball(3.0, false), || painted_ball(2.0, false));
        assert_eq!(plans, 0, "the step back taken while the trees plan for the edit finds the first plan: it plans none");
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    /// A step back to the plate's before and forth again has the print times at once: the ones
    /// made for them then, kept with their plans, which are a fresh engine's. Two edits in a row
    /// before them, the second while the trees plan for the first: the base's plan survives
    /// them, and the steps trace, plan and make nothing of the trees afresh. The UI asks for
    /// each while a worker holds the caches, and its calls return.
    #[test]
    fn steps_back_and_forth_have_the_print_times_kept_with_their_plans() {
        /// The newest whole revision's print time as asked, and whether it was kept.
        fn timed(e: &LiveEngine, rx: &mpsc::Receiver<LiveEvent>) -> (Arc<Estimate>, bool) {
            // Asked while a worker holds the caches: the UI's calls read what is kept, and the
            // code a live patch checks, without them.
            let (kept, patched) = while_a_worker_holds_the_caches(e, |e| {
                let kept = e.estimate_kept();
                e.estimate();
                (kept, e.code_patched())
            });
            assert!(!patched, "no live patch landed");
            // The first print time to come, once its records have come too: a kept one goes at
            // once, its records after it.
            let mut first = None;
            loop {
                match rx.recv().expect("a print time") {
                    LiveEvent::Estimated { estimate, streamed, .. } => {
                        let first = first.get_or_insert(estimate);
                        if streamed {
                            return (first.clone(), kept);
                        }
                    }
                    LiveEvent::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
        }
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (shown, first_shown) = mpsc::channel::<()>();
        let (go, wait) = mpsc::channel::<()>();
        let gate = Mutex::new(Some((shown, wait)));
        let a = armed.clone();
        let (e, rx) = engine_seeing(move |ev| {
            if a.load(Ordering::Acquire) && matches!(ev, LiveEvent::PartSupports { part: 0, done: false, layers, .. } if !layers.is_empty()) {
                if let Some((shown, wait)) = gate.lock().unwrap().take() {
                    shown.send(()).unwrap();
                    wait.recv().expect("the next edit is in");
                }
            }
        });
        e.settle(1, narrow_capped_post(0.0, 0.0, 0.0));
        settled(&rx, 1);
        let (first, kept) = timed(&e, &rx);
        assert!(!kept, "a revision new to the engine has its print time made");
        armed.store(true, Ordering::Release);
        e.set_input(narrow_capped_post(0.0, 0.0, 0.6));
        first_shown.recv().expect("the trees show for the edit");
        e.settle(2, narrow_capped_post(0.0, 0.0, 0.9));
        go.send(()).unwrap();
        settled(&rx, 2);
        idle(&e);
        let (edited, _) = timed(&e, &rx);
        let work = |e: &LiveEngine| (e.traced_count(), e.parts_planned(), e.tree_work());
        let before = work(&e);
        e.settle(3, narrow_capped_post(0.0, 0.0, 0.0));
        let back = settled(&rx, 3);
        assert_eq!(e.parts_planned(), before.1, "the base's plan survives the edits: the step back plans nothing");
        let (again, kept) = timed(&e, &rx);
        assert!(kept && Arc::ptr_eq(&again, &first), "the step back has the print time made for it");
        e.settle(4, narrow_capped_post(0.0, 0.0, 0.9));
        settled(&rx, 4);
        let (forth, kept) = timed(&e, &rx);
        assert!(kept && Arc::ptr_eq(&forth, &edited), "the step forth has the print time made for it");
        assert_eq!(work(&e), before, "the steps trace, plan and make nothing of the trees afresh");
        let (e, rx) = engine();
        e.settle(1, narrow_capped_post(0.0, 0.0, 0.0));
        let fresh = settled(&rx, 1);
        let (made, _) = timed(&e, &rx);
        assert!(back.gcode == fresh.gcode, "the step back slices as a fresh engine");
        assert!(format!("{:?}", again.stats) == format!("{:?}", made.stats) && again.timeline.total == made.timeline.total, "the kept print time is a fresh engine's");
    }

    /// Two edits in a row that grow a knob low on the side of a block, the second while the trees
    /// plan for the first: the trees of a cap over the block stand on it, over the knob's reach,
    /// and those of the cap past that side on the bed, by the knob. The plan the second cuts short
    /// leaves the trees as they were, and the second's takes those on the block, smoothing and
    /// drawing afresh those by the knob alone: fewer than half the trees, and of the branches and
    /// groups, a fresh engine's plan smooths and draws. The slice is a fresh engine's.
    #[test]
    fn an_edit_under_a_ledge_takes_the_trees_on_it() {
        let (before, after, plans, r, fresh, made) = edits_in_a_row(ledged_post(0.0), ledged_post(0.6), || ledged_post(0.9));
        assert!(before.prepared == 1 && before.smoothed > 0 && before.drawn > 0, "the first plan makes the trees: {before:?}");
        assert_eq!(plans, 1, "the first edit's plan is cut short");
        let (smoothed, drawn) = (after.smoothed - before.smoothed, after.drawn - before.drawn);
        assert!(smoothed > 0 && smoothed * 2 < made.smoothed, "{smoothed} trees smoothed against a fresh engine's {}: {after:?}", made.smoothed);
        assert!(drawn > 0 && drawn * 2 < made.drawn, "{drawn} branches and groups drawn against a fresh engine's {}: {after:?}", made.drawn);
        assert!(r.gcode == fresh.gcode, "the slice is a fresh engine's");
    }

    /// Off: inputs are recorded and nothing runs; on: the newest state slices.
    #[test]
    fn disabled_does_nothing_until_enabled() {
        let (e, rx) = engine();
        e.set_enabled(false);
        let plate = Arc::new(plate());
        e.set_input(input(&plate));
        e.set_transform(1, translate(5.0, 0.0));
        // The driver is started (running set) in the call that asks for work, not later.
        assert!(!e.shared.state.lock().unwrap().running && rx.try_recv().is_err(), "no work while off");
        e.set_enabled(true);
        assert!(e.shared.state.lock().unwrap().running, "work starts when it is on again");
        loop {
            if let LiveEvent::Contours { parts, .. } = rx.recv().expect("contours once on") {
                assert_eq!(parts[1].1, Pt::from_mm(5.0, 0.0));
                break;
            }
        }
    }
