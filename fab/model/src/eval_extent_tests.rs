    use super::*;
    use makepad_csg_graph::{SdfNode, SdfShape};

    /// A field's box in the printer frame and under a scaled quarter turn is its model-frame box
    /// with the axes swapped and flipped: one search per shape, the box that search finds.
    #[test]
    fn swapped_axes_reuse_the_model_box() {
        let box_ = SdfNode::Box { size: [20.0, 10.0, 6.0], radius: 0.0 };
        let shape = SdfShape { root: SdfNode::Transform { at: [1.0, 2.0, 3.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(box_) }, min: [-15.0, -10.0, -10.0], max: [16.0, 13.0, 13.0], materials: Vec::new() };
        let key = shape.key();
        let model = extent_of(&shape, key, &IDENTITY3).unwrap();
        let printer = extent_of(&shape, key, &TO_PRINTER).unwrap();
        let r = rotation_xyz([0.0, 0.0, 90.0]);
        let turn: [[f64; 4]; 3] = std::array::from_fn(|i| [2.0 * r[i][0], 2.0 * r[i][1], 2.0 * r[i][2], 5.0]);
        let turned = extent_of(&shape, key, &turn).unwrap();
        let searches = PROVEN.lock().unwrap().as_ref().map_or(0, |p| p.map.keys().filter(|(k, _)| *k == key).count());
        assert_eq!(searches, 1, "one search per shape");
        assert_eq!((printer.min, printer.max), ([model.min[0], -model.max[2], model.min[1]], [model.max[0], -model.min[2], model.max[1]]));
        // x' = -2y + 5, y' = 2x + 5, z' = 2z + 5
        let near = |a: [f64; 3], b: [f64; 3], tol: f64| (0..3).all(|k| (a[k] - b[k]).abs() <= tol);
        assert!(near(turned.min, [5.0 - 2.0 * model.max[1], 5.0 + 2.0 * model.min[0], 5.0 + 2.0 * model.min[2]], 1e-9), "{turned:?}");
        assert!(near(turned.max, [5.0 - 2.0 * model.min[1], 5.0 + 2.0 * model.max[0], 5.0 + 2.0 * model.max[2]], 1e-9), "{turned:?}");
        let Extent { min: lo, max: hi, .. } = makepad_csg_sdf::shape_bounds(&shape, &TO_PRINTER, EXTENT_TOL).unwrap();
        assert!(near(lo, printer.min, 2.0 * EXTENT_TOL) && near(hi, printer.max, 2.0 * EXTENT_TOL), "{lo:?} {hi:?} vs {printer:?}");
        assert!(near(model.min, [-9.0, -3.0, 0.0], 2.0 * EXTENT_TOL) && near(model.max, [11.0, 7.0, 6.0], 2.0 * EXTENT_TOL), "{model:?}");
    }

    /// A proof its job's cancel stops comes back open, reading nothing, and is never kept: the
    /// next one, no cancel raised, reads the field and closes every side to the tolerance.
    #[test]
    fn a_cancelled_proof_is_never_kept() {
        let ball = SdfNode::Sphere { radius: 4.25 };
        let shape = SdfShape { root: SdfNode::Transform { at: [0.5, -1.5, 2.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(ball) }, min: [-9.0; 3], max: [9.0; 3], materials: Vec::new() };
        let key = shape.key();
        let job = makepad_jobs::JobSpec::new("a proof").start();
        assert!(makepad_jobs::board().cancel(job.reporter().id()));
        let stopped = makepad_jobs::with_current(Some(job.reporter()), || extent_of(&shape, key, &IDENTITY3)).unwrap();
        job.cancelled();
        let proven = extent_of(&shape, key, &IDENTITY3).unwrap();
        let sides = |e: &Extent| e.work.iter().flatten().map(|w| (w.evaluations, w.budget_exhausted)).collect::<Vec<_>>();
        assert!(stopped.work.iter().flatten().all(|w| w.evaluations == 0 && w.budget_exhausted), "a cancelled proof reads nothing: {:?}", sides(&stopped));
        assert!(proven.work.iter().flatten().all(|w| w.evaluations > 0 && !w.budget_exhausted), "the proof after it is its own, every side read: {:?}", sides(&proven));
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() <= 2.0 * EXTENT_TOL);
        assert!(near(proven.min, [-3.75, -5.75, -2.25]) && near(proven.max, [4.75, 2.75, 6.25]), "{proven:?}");
    }

    /// A part above the plate floats unless it stands on printed material: a block on a block is
    /// held, and so is one on it in turn; one more than a layer above it, or on its edge alone,
    /// floats, and so does one standing on a block that floats.
    #[test]
    fn a_part_standing_on_another_is_held_and_one_a_gap_above_it_floats() {
        // A block by its model-frame half size and centre (the printer's z is the model's y).
        let block = |half: [f64; 3], at: [f64; 3]| {
            let root = SdfNode::Transform { at, rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: half.map(|h| 2.0 * h), radius: 0.0 }) };
            let shape = SdfShape { root, min: std::array::from_fn(|k| at[k] - half[k]), max: std::array::from_fn(|k| at[k] + half[k]), materials: Vec::new() };
            let key = shape.key();
            (Arc::new(shape), key)
        };
        let machine = Machine::dual_nozzle_350();
        let base = block([10.0, 2.0, 10.0], [0.0, 2.0, 0.0]);
        // (on the base's top at 4 mm: the blocks, whether each is held)
        let stacks = [
            (vec![block([4.0, 2.0, 4.0], [0.0, 6.0, 0.0]), block([2.0, 1.0, 2.0], [0.0, 9.0, 0.0])], [true, true]),
            (vec![block([4.0, 2.0, 4.0], [0.0, 6.3, 0.0]), block([2.0, 1.0, 2.0], [0.0, 9.3, 0.0])], [false, false]),
            (vec![block([4.0, 2.0, 4.0], [14.0, 6.0, 0.0])], [false, false]),
        ];
        for (blocks, held) in stacks {
            let shapes: Vec<_> = std::iter::once(base.clone()).chain(blocks).collect();
            let mut parts: Vec<Part> = shapes.iter().enumerate().map(|(i, (s, _))| {
                let mesh = PartMesh { positions: vec![[s.min[0], -s.max[2], s.min[1]], [s.max[0], -s.min[2], s.max[1]]], triangles: Vec::new() };
                Part { body_of: None, print_mesh: None, paint: None, print: Vec::new(), object: "stack".into(), name: format!("p{i}"), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() }
            }).collect();
            let mut render = vec![RenderMesh::default(); parts.len()];
            let rests: Vec<_> = shapes.iter().map(|s| Some(s.clone())).collect();
            let (n, layer) = (parts.len(), 0.2);
            layout(&machine, &Rim::default(), false, DEFAULT_ARRANGE_GAP, true, &mut BTreeMap::new(), &mut parts, &mut render, &BTreeMap::new(), &vec!["stack".to_string(); n], &BTreeMap::new(), &vec![None; n], &rests, &rests.iter().map(|r| r.as_ref().map(|(s, _)| s.clone())).collect::<Vec<_>>(), &[], layer, &mut |shape, key, m| extent_of(shape, key, m));
            for (k, part) in parts.iter().enumerate().skip(1) {
                assert!(machine::check_part(&machine, part).is_empty(), "no verdict before its proof");
                part.prove_floor();
                let floats = machine::check_part(&machine, part).iter().any(|i| matches!(i, machine::Issue::Floating { .. }));
                assert_eq!(floats, !held[k - 1], "block {k} of {:?}", part.mesh.bounds());
            }
            assert!(machine::check_part(&machine, &parts[0]).is_empty(), "the base rests on the plate");
        }
    }

    /// An assembly part whose tree box lies above a floor its object already has cannot set the
    /// object's rest: the layout leaves its floor pending (no proof runs in the evaluate), and the
    /// analysis that proves it gets the bottom proof's figure, dropped with the part.
    #[test]
    fn a_raised_part_proves_its_floor_when_asked() {
        // A block by its model-frame size and centre (the printer's z is the model's y).
        let block = |size: [f64; 3], at: [f64; 3]| {
            let root = SdfNode::Transform { at, rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Box { size, radius: 0.0 }) };
            let shape = SdfShape { root, min: std::array::from_fn(|k| at[k] - size[k]), max: std::array::from_fn(|k| at[k] + size[k]), materials: Vec::new() };
            let key = shape.key();
            (Arc::new(shape), key)
        };
        let part = |name: &str, (shape, _): &(Arc<SdfShape>, [u8; 32])| {
            let (lo, hi) = (shape.min, shape.max);
            let mesh = PartMesh { positions: vec![[lo[0], -hi[2], lo[1]], [hi[0], -lo[2], hi[1]]], triangles: Vec::new() };
            Part { body_of: None, print_mesh: None, paint: None, print: Vec::new(), object: "assembly".into(), name: name.into(), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() }
        };
        let witness = |(shape, key): &(Arc<SdfShape>, [u8; 32])| bottom_of(shape, *key, &TO_PRINTER).and_then(|b| b.witness).unwrap();
        let machine = Machine::dual_nozzle_350();
        let base = block([10.0, 4.0, 10.0], [0.0, 2.0, 0.0]);
        let raised = block([4.0, 4.0, 4.0], [0.0, 20.0, 0.0]);
        let reaching = block([4.0, 4.0, 4.0], [12.0, 1.0, 0.0]);
        // (its parts, the one that sets the rest)
        for (shapes, rests_on) in [([&base, &raised], 0), ([&base, &reaching], 1)] {
            let mut parts: Vec<Part> = shapes.iter().enumerate().map(|(i, s)| part(&format!("p{i}"), s)).collect();
            let mut render = vec![RenderMesh::default(); 2];
            let group = vec!["assembly".to_string(); 2];
            let fields = vec![None, None];
            let rests: Vec<_> = shapes.iter().map(|s| Some((*s).clone())).collect();
            let (_, _, _, gaps, _) = layout(&machine, &Rim::default(), false, DEFAULT_ARRANGE_GAP, true, &mut BTreeMap::new(), &mut parts, &mut render, &BTreeMap::new(), &group, &BTreeMap::new(), &fields, &rests, &rests.iter().map(|r| r.as_ref().map(|(s, _)| s.clone())).collect::<Vec<_>>(), &[], 0.2, &mut |shape, key, m| extent_of(shape, key, m));
            assert!(gaps.is_empty(), "a block's bottom closes: {gaps:?}");
            let (setter, other) = (rests_on, 1 - rests_on);
            assert_eq!(parts[setter].known_floor(), Some(0.0), "the lowest part is proven and rests on the bed");
            assert_eq!(parts[other].known_floor(), None, "the part above it is left pending");
            assert!(machine::check_part(&machine, &parts[other]).iter().all(|i| !matches!(i, machine::Issue::Floating { .. })), "no verdict before its proof");
            let copy = parts[other].clone();
            copy.prove_floor();
            // The drop is the setter's floor: the other's proven floor, moved by it.
            let gap = witness(shapes[other]) + -witness(shapes[setter]);
            assert_eq!(parts[other].known_floor(), Some(gap), "copies share the proof");
            assert_eq!(parts[other].floor(), gap);
            if gap > 0.5 {
                assert!(machine::check_part(&machine, &parts[other]).contains(&machine::Issue::Floating { gap }));
            }
        }
    }

    /// A field steeper than a distance (twice a box's) with a wide flat bottom, in a box 5 mm
    /// looser below: its bottom proof ends on its budget, short of the tolerance.
    struct Steep;
    impl makepad_csg_sdf::Sdf3 for Steep {
        fn distance(&self, p: makepad_csg_math::Vec3d) -> f64 {
            2.0 * (p.x.abs() - 30.0).max((p.y - 5.0).abs() - 5.0).max(p.z.abs() - 30.0)
        }
    }

    /// An assembly part resting by such a shape is reported with how far below its object's rest
    /// its solid may still reach; one raised above another part's floor cannot and is not.
    #[test]
    fn a_rest_set_by_an_open_bottom_is_reported() {
        let kernel = makepad_csg_graph::SdfKernel { key: 0x57ee9, field: Arc::new(Steep), splash: None, bounds: Some(([-35.0, -5.0, -35.0], [35.0, 15.0, 35.0])), solid: None };
        let steep = |y: f64| {
            let root = SdfNode::Transform { at: [0.0, y, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Kernel(kernel.clone())) };
            let shape = SdfShape { root, min: [-35.0, y - 5.0, -35.0], max: [35.0, y + 15.0, 35.0], materials: Vec::new() };
            let key = shape.key();
            (Arc::new(shape), key)
        };
        let block = {
            let root = SdfNode::Transform { at: [40.0, 2.0, 0.0], rotate: [0.0; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: [4.0, 4.0, 4.0], radius: 0.0 }) };
            let shape = SdfShape { root, min: [36.0, -2.0, -4.0], max: [44.0, 6.0, 4.0], materials: Vec::new() };
            let key = shape.key();
            (Arc::new(shape), key)
        };
        let machine = Machine::dual_nozzle_350();
        // (the steep part's height, whether its bottom may reach below the rest)
        for (y, sets) in [(0.0, true), (20.0, false)] {
            let shapes = [steep(y), block.clone()];
            let mut parts: Vec<Part> = shapes.iter().enumerate().map(|(i, (s, _))| {
                let mesh = PartMesh { positions: vec![[s.min[0], -s.max[2], s.min[1]], [s.max[0], -s.min[2], s.max[1]]], triangles: Vec::new() };
                Part { body_of: None, print_mesh: None, paint: None, print: Vec::new(), object: "assembly".into(), name: format!("p{i}"), filament: 1, color: [1.0; 4], nozzle: None, mesh, field_bounds: None, field_floor: None, ..Default::default() }
            }).collect();
            let mut render = vec![RenderMesh::default(); 2];
            let rests: Vec<_> = shapes.iter().map(|s| Some(s.clone())).collect();
            let (_, _, _, gaps, _) = layout(&machine, &Rim::default(), false, DEFAULT_ARRANGE_GAP, true, &mut BTreeMap::new(), &mut parts, &mut render, &BTreeMap::new(), &vec!["assembly".to_string(); 2], &BTreeMap::new(), &[None, None], &rests, &rests.iter().map(|r| r.as_ref().map(|(s, _)| s.clone())).collect::<Vec<_>>(), &[], 0.2, &mut |shape, key, m| extent_of(shape, key, m));
            if sets {
                let witness = |(shape, key): &(Arc<SdfShape>, [u8; 32])| bottom_of(shape, *key, &TO_PRINTER).unwrap();
                let (b, block) = (witness(&shapes[0]), witness(&shapes[1]));
                assert!(b.work.budget_exhausted, "the flat bottom must stay open: {b:?}");
                let rest = b.witness.unwrap().min(block.witness.unwrap());
                assert_eq!(gaps, vec![(0, rest - b.bound)]);
                assert!(gaps[0].1 > EXTENT_TOL);
            } else {
                assert_eq!(parts[0].known_floor(), None, "the raised steep part is left pending");
                assert!(gaps.is_empty(), "{gaps:?}");
            }
        }
    }
