
    use super::*;
    use crate::math::Vec3;

    fn ext(a: [f64; 3], b: [f64; 3]) -> Extent3d {
        Extent3d::from_points(Vec3::new(a[0], a[1], a[2]), Vec3::new(b[0], b[1], b[2]))
    }

    fn unit_box() -> Extent3d {
        ext([0.0; 3], [1.0; 3])
    }

    #[test]
    fn a_tree_keeps_its_checked_height_until_it_changes() {
        let mut t: Tree<u32> = Tree::new_spatial(&ext([0.0; 3], [10.0; 3]));
        for i in 0..30u32 {
            let x = f64::from(i) * 0.3;
            t.add_to_spatial_tree(
                &ext([x, 0.0, 0.0], [x + 0.1, 0.1, 0.1]),
                Some(i),
                NodeGeomType::Default,
            )
            .unwrap();
        }
        let top = t.top_node().unwrap();
        let measured = std::cell::Cell::new(0);
        let measure = || {
            measured.set(measured.get() + 1);
            Ok(4)
        };
        assert_eq!(t.checked_height(top, measure).unwrap(), (4, false));
        assert_eq!(t.checked_height(top, measure).unwrap(), (4, true));
        assert_eq!(measured.get(), 1, "an unchanged tree is measured once");
        // Another node is measured each time; the kept one stays.
        let other_node = NodeId(t.nodes().len() - 1);
        assert_ne!(other_node, top);
        assert_eq!(t.checked_height(other_node, || Ok(9)).unwrap(), (9, false));
        assert_eq!(t.checked_height(top, measure).unwrap(), (4, true));
        // A failed measure is not kept.
        let fresh: Tree<u32> = t.clone();
        let mut other = fresh.clone();
        other.set_top_node(Some(top));
        assert!(other
            .checked_height(top, || Err(SolidError::InvalidInput {
                operation: "test",
                reason: "cyclic"
            }))
            .is_err());
        assert_eq!(other.checked_height(top, measure).unwrap(), (4, false));
        // What a tree is does not include what it kept.
        assert_eq!(fresh, Tree::clone(&other));
        // Any change forgets it: here a node added, and a node lent out mutably.
        t.add_to_spatial_tree(&ext([5.0; 3], [5.1; 3]), Some(99), NodeGeomType::Default)
            .unwrap();
        // A copy with the same links shares what either checks: a curve cache hands each caller
        // its tree retagged, and the height one caller's solve checked serves the next.
        let copy = t.clone();
        assert_eq!(
            copy.checked_height(top, measure).unwrap(),
            (4, false),
            "the added node made the copy measure again"
        );
        assert_eq!(copy.checked_height(top, || Ok(7)).unwrap(), (4, true));
        let retagged: Tree<u64> = t
            .retag_curve_tree(None)
            .unwrap_or_else(|| t.map_objects(|o| Ok(u64::from(o))).unwrap());
        assert_eq!(retagged.checked_height(top, measure).unwrap(), (4, true));
        assert_eq!(t.checked_height(top, measure).unwrap(), (4, true));
        let _ = t.node_mut(top).unwrap();
        assert_eq!(t.checked_height(top, measure).unwrap(), (4, false));
        assert_eq!(measured.get(), 4);
    }

    #[test]
    fn spatial_insert_and_query() {
        let mut t: Tree<u32> = Tree::new_spatial(&ext([0.0; 3], [10.0; 3]));
        for i in 0..30u32 {
            let x = f64::from(i) * 0.3;
            t.add_to_spatial_tree(
                &ext([x, 0.0, 0.0], [x + 0.1, 0.1, 0.1]),
                Some(i),
                NodeGeomType::Default,
            )
            .unwrap();
        }
        assert!(t.nodes().len() > 1, "a leaf with 10+ objects is split");
        assert_eq!(t.object_list().unwrap().len(), 30);
        let hits = t.objects_in_box(&ext([0.0; 3], [0.35, 1.0, 1.0])).unwrap();
        let mut ids: Vec<u32> = hits.into_iter().flatten().collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![0, 1]);
        assert!(t.intersects_box(&unit_box()).unwrap());
        assert!(!t.intersects_box(&ext([20.0; 3], [21.0; 3])).unwrap());
    }

    #[test]
    fn re_adding_grows_box_and_remove() {
        let mut t: Tree<u32> = Tree::new_spatial(&ext([0.0; 3], [10.0; 3]));
        t.add_to_spatial_tree(&unit_box(), Some(7), NodeGeomType::Default)
            .unwrap();
        t.add_to_spatial_tree(&ext([0.5; 3], [2.0; 3]), Some(7), NodeGeomType::Default)
            .unwrap();
        assert_eq!(t.lists().len(), 1);
        assert_eq!(t.lists()[0].bbox, ext([0.0; 3], [2.0; 3]));
        assert!(t.rm_from_spatial_tree(&unit_box(), Some(7)).unwrap());
        assert!(!t.rm_from_spatial_tree(&unit_box(), Some(7)).unwrap());
        assert!(t.object_list().unwrap().is_empty());
    }

    #[test]
    fn outside_box_rebuilds() {
        let mut t: Tree<u32> = Tree::new_spatial(&unit_box());
        t.add_to_spatial_tree(&unit_box(), Some(1), NodeGeomType::LineSeg)
            .unwrap();
        t.add_to_spatial_tree(&ext([5.0; 3], [6.0; 3]), Some(2), NodeGeomType::LineSeg)
            .unwrap();
        let top = t.node(t.top_node().unwrap()).unwrap();
        assert_eq!(top.geom_type, NodeGeomType::LineSeg);
        assert!(ext([5.0; 3], [6.0; 3]).is_contained_by(&top.bbox, 0.0));
        assert_eq!(t.object_list().unwrap().len(), 2);
        // extent-only check
        t.add_to_spatial_tree(&ext([-9.0; 3], [0.0; 3]), None, NodeGeomType::Default)
            .unwrap();
        assert_eq!(t.object_list().unwrap().len(), 2);
    }

    #[test]
    fn non_finite_boxes_rebuild_at_most_once() {
        let mut t: Tree<u32> = Tree::new_spatial(&unit_box());
        t.add_to_spatial_tree(&unit_box(), Some(1), NodeGeomType::Default)
            .unwrap();
        let nan = ext([f64::NAN, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let _ = t.add_to_spatial_tree(&nan, Some(2), NodeGeomType::Default);
        let inf = ext([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);
        let _ = t.add_to_spatial_tree(&inf, Some(3), NodeGeomType::Default);
        assert!(t.object_list().is_ok());
    }

    #[test]
    fn empty_tree_errors_and_point_tree() {
        let t: Tree<u32> = Tree::new(None);
        assert!(t.find_node(&unit_box()).is_err());
        assert!(t.objects_in_box(&unit_box()).is_err());
        let mut t2 = t.clone();
        assert!(!t2.rm_from_spatial_tree(&unit_box(), Some(1)).unwrap());
        let p: Tree<u32> = Tree::from_point(Vec3::new(1.0, 2.0, 3.0), 0.5, true);
        assert_eq!(p.nodes()[0].bbox, ext([0.5, 1.5, 2.5], [1.5, 2.5, 3.5]));
        assert_eq!(
            p.objects_in_box(&ext([0.0; 3], [5.0; 3])).unwrap(),
            vec![None]
        );
        assert_eq!(p.type_string(), "SmTree_TYPE");
        assert!(p.is_kind_of(Tree::<u32>::TYPE) && !p.is_kind_of(1));
    }

    /// Nonempty, distinguishable data: empty slices could share dangling pointers.
    fn curve_tree() -> Tree<u32> {
        let mut tree = Tree::new(Some(TreeOwner::CurveCache));
        let aux = |length| BezierAux1d {
            max_length: length,
            ..BezierAux1d::default()
        };
        tree.set_curve_data(
            vec![
                BezierSpan {
                    aux: aux(3.0),
                    ..BezierSpan::default()
                },
                BezierSpan {
                    aux: aux(7.0),
                    ..BezierSpan::default()
                },
            ],
            vec![aux(11.0)],
            Some(17),
        );
        for data in [CurveSpanRef::Parent(0), CurveSpanRef::Span(1)] {
            tree.add_node(TreeNode {
                data: NodeData::Curve(data),
                ..TreeNode::new()
            });
        }
        tree.set_top_node(Some(NodeId(0)));
        tree
    }

    fn assert_shared_curve_data<P>(source: &Tree<u32>, other: &Tree<P>) {
        assert_eq!(source.curve_spans().len(), 2);
        assert_eq!(source.curve_parents().len(), 1);
        assert_eq!(source.curve_spans(), other.curve_spans());
        assert_eq!(source.curve_parents(), other.curve_parents());
        assert!(
            std::ptr::eq(source.curve_spans().as_ptr(), other.curve_spans().as_ptr()),
            "immutable curve spans were copied"
        );
        assert!(
            std::ptr::eq(
                source.curve_parents().as_ptr(),
                other.curve_parents().as_ptr()
            ),
            "immutable curve parents were copied"
        );
    }

    #[test]
    fn empty_curve_data_preserves_tree_equality() {
        let empty: Tree<u32> = Tree::new(None);
        let mut copy = empty.clone();
        copy.set_curve_data(Vec::new(), Vec::new(), None);
        assert_eq!(copy, empty);
        let mapped = copy.map_objects(|o| Ok(u64::from(o))).unwrap();
        assert_eq!(mapped, Tree::<u64>::new(None));
    }

    #[test]
    fn cloned_curve_tree_shares_completed_data() {
        let tree = curve_tree();
        let mut copy = tree.clone();
        assert_eq!(copy, tree);
        assert_shared_curve_data(&tree, &copy);
        copy.node_mut(NodeId(1)).unwrap().data = NodeData::None;
        assert_eq!(
            tree.curve_span(tree.node(NodeId(1)).unwrap())
                .unwrap()
                .aux
                .max_length,
            7.0
        );
        copy.set_curve_data(Vec::new(), Vec::new(), Some(99));
        assert!(copy.curve_spans().is_empty());
        assert!(copy.curve_parents().is_empty());
        assert_eq!(tree.owner_object().unwrap(), Some(17));
        assert_eq!(
            tree.curve_aux(tree.node(NodeId(0)).unwrap())
                .unwrap()
                .max_length,
            11.0
        );
    }

    #[test]
    fn mapped_curve_tree_shares_completed_data() {
        let tree = curve_tree();
        let mut mapped = tree.map_objects(|o| Ok(u64::from(o) + 100)).unwrap();
        assert_eq!(mapped.owner_object().unwrap(), Some(117));
        assert_eq!(tree.owner_object().unwrap(), Some(17));
        assert_eq!(mapped.top_node(), tree.top_node());
        assert_shared_curve_data(&tree, &mapped);
        assert_eq!(
            mapped
                .curve_span(mapped.node(NodeId(1)).unwrap())
                .unwrap()
                .aux
                .max_length,
            7.0
        );
        mapped.set_curve_data(Vec::new(), Vec::new(), None);
        assert_eq!(tree.curve_spans().len(), 2);
        assert_eq!(mapped.owner_object().unwrap(), None);
    }

    #[test]
    fn retagged_curve_tree_shares_completed_data() {
        let mut tree = curve_tree();
        let retagged = tree.retag_curve_tree(Some(-23i64)).unwrap();
        assert_eq!(retagged.owner_object().unwrap(), Some(-23));
        assert_shared_curve_data(&tree, &retagged);
        tree.set_curve_data(Vec::new(), Vec::new(), None);
        drop(tree);
        assert_eq!(
            retagged
                .curve_span(retagged.node(NodeId(1)).unwrap())
                .unwrap()
                .aux
                .max_length,
            7.0
        );
        assert_eq!(
            retagged
                .curve_aux(retagged.node(NodeId(0)).unwrap())
                .unwrap()
                .max_length,
            11.0
        );
    }

    fn surf(split: SplitDir) -> NodeData<u32> {
        NodeData::Surface(SurfaceAux {
            split_dir: split,
            ..SurfaceAux::default()
        })
    }

    /// 2x2 grid: root split U into left (L) / right (R), both split V.
    fn grid() -> (Tree<u32>, [NodeId; 7]) {
        let mut t: Tree<u32> = Tree::new(None);
        let mk = |t: &mut Tree<u32>, parent: Option<NodeId>, split| {
            t.add_node(TreeNode {
                parent,
                aux_type: AuxDataType::AuxData,
                data: surf(split),
                ..TreeNode::new()
            })
        };
        let root = mk(&mut t, None, SplitDir::U);
        let l = mk(&mut t, Some(root), SplitDir::V);
        let r = mk(&mut t, Some(root), SplitDir::V);
        let lb = mk(&mut t, Some(l), SplitDir::Unknown);
        let lt = mk(&mut t, Some(l), SplitDir::Unknown);
        let rb = mk(&mut t, Some(r), SplitDir::Unknown);
        let rt = mk(&mut t, Some(r), SplitDir::Unknown);
        t.node_mut(root).unwrap().child1 = Some(l);
        t.node_mut(root).unwrap().child2 = Some(r);
        t.node_mut(l).unwrap().child1 = Some(lb);
        t.node_mut(l).unwrap().child2 = Some(lt);
        t.node_mut(r).unwrap().child1 = Some(rb);
        t.node_mut(r).unwrap().child2 = Some(rt);
        t.set_top_node(Some(root));
        (t, [root, l, r, lb, lt, rb, rt])
    }

    #[test]
    fn mapped_surface_tree_preserves_neighbors_and_classification() {
        let (mut tree, [root, _, _, leaf, _, _, _]) = grid();
        tree.set_owner_surface(Some(7));
        if let NodeData::Surface(aux) = &mut tree.node_mut(leaf).unwrap().data {
            aux.face = Some(3);
            aux.surface = Some(7);
            aux.node_class = NodeClass::Inside;
            aux.is_marked = true;
        }
        let mapped = tree
            .map_objects(|object| Ok(u64::from(object) + 1000))
            .unwrap();
        assert_eq!(mapped.top, Some(root));
        assert_eq!(mapped.owner_surface, Some(1007));
        assert_eq!(
            mapped.neighbors(leaf).unwrap(),
            tree.neighbors(leaf).unwrap()
        );
        let NodeData::Surface(aux) = mapped.node(leaf).unwrap().data else {
            panic!("mapped surface lost its classification data");
        };
        assert_eq!(aux.face, Some(1003));
        assert_eq!(aux.surface, Some(1007));
        assert_eq!(aux.node_class, NodeClass::Inside);
        assert!(aux.is_marked);
        assert!(tree
            .map_objects::<u64>(|_| Err(SolidError::sm_err("test resolver")))
            .is_err());
        assert_eq!(tree.owner_surface, Some(7));
    }

    #[test]
    fn grid_neighbors() {
        let (t, [_, _, _, lb, lt, rb, rt]) = grid();
        assert_eq!(t.right_neighbors(lb).unwrap(), vec![rb]);
        assert_eq!(t.left_neighbors(rt).unwrap(), vec![lt]);
        assert_eq!(t.top_neighbors(lb).unwrap(), vec![lt]);
        assert_eq!(t.bot_neighbors(rt).unwrap(), vec![rb]);
        assert_eq!(t.neighbors(lt).unwrap(), vec![rt, lb]);
    }

    #[test]
    fn cyclic_links_are_errors() {
        // a subdivision node that is its own parent and child
        let (mut t, [_, l, ..]) = grid();
        let a = t.node_mut(l).unwrap();
        a.parent = Some(l);
        a.child1 = Some(l);
        assert!(matches!(
            t.left_neighbors(l),
            Err(SolidError::InvalidInput { .. })
        ));
        // a spatial tree whose top node is its own child
        let mut s: Tree<u32> = Tree::new_spatial(&ext([0.0; 3], [4.0; 3]));
        let top = s.node_mut(NodeId(0)).unwrap();
        top.child1 = Some(NodeId(0));
        top.child2 = Some(NodeId(0));
        assert!(matches!(
            s.find_node(&unit_box()),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    fn surface_leaf(t: &mut Tree<u32>, parent: Option<NodeId>) -> NodeId {
        t.add_node(TreeNode {
            parent,
            aux_type: AuxDataType::AuxData,
            data: surf(SplitDir::Unknown),
            ..TreeNode::new()
        })
    }

    fn split_surface_leaf(t: &mut Tree<u32>, node: NodeId, split: SplitDir) -> [NodeId; 2] {
        let c1 = surface_leaf(t, Some(node));
        let c2 = surface_leaf(t, Some(node));
        let n = t.node_mut(node).unwrap();
        n.data = surf(split);
        n.child1 = Some(c1);
        n.child2 = Some(c2);
        [c1, c2]
    }

    #[test]
    fn right_neighbors_deep_u_split_sibling_chain() {
        let mut t = Tree::new(None);
        let root = surface_leaf(&mut t, None);
        t.set_top_node(Some(root));
        let [left, mut facing] = split_surface_leaf(&mut t, root, SplitDir::U);
        // Linear-time public-API construction: append two arena nodes and update
        // just their parent per level, with no ancestor walks or tree cloning.
        for _ in 0..20_000 {
            [facing, _] = split_surface_leaf(&mut t, facing, SplitDir::U);
        }
        assert_eq!(t.right_neighbors(left).unwrap(), vec![facing]);
    }

    #[test]
    fn mixed_split_neighbors_preserve_depth_first_order() {
        let mut t = Tree::new(None);
        let root = surface_leaf(&mut t, None);
        t.set_top_node(Some(root));
        let [left, right] = split_surface_leaf(&mut t, root, SplitDir::U);
        let [lb, lt] = split_surface_leaf(&mut t, left, SplitDir::V);
        let [rb, rt] = split_surface_leaf(&mut t, right, SplitDir::V);
        let [rb_facing, _] = split_surface_leaf(&mut t, rb, SplitDir::U);
        let [rbb, rbt] = split_surface_leaf(&mut t, rb_facing, SplitDir::V);
        let [rbt_facing, _] = split_surface_leaf(&mut t, rbt, SplitDir::U);
        let [rtb, rtt] = split_surface_leaf(&mut t, rt, SplitDir::V);
        assert_eq!(
            t.right_neighbors(left).unwrap(),
            vec![rbb, rbt_facing, rtb, rtt]
        );
        // The left V split supplies nonzero target_count and both target bits.
        assert_eq!(t.right_neighbors(lb).unwrap(), vec![rbb, rbt_facing]);
        assert_eq!(t.right_neighbors(lt).unwrap(), vec![rtb, rtt]);
    }

    #[test]
    fn downward_side_cycles_preserve_error_timing() {
        for split in [SplitDir::U, SplitDir::V] {
            let (mut t, [_, left, right, ..]) = grid();
            let n = t.node_mut(right).unwrap();
            n.data = surf(split);
            n.child1 = Some(right);
            // For a cross split, child 2 must not be resolved before the cyclic
            // child-1 descent returns its error.
            n.child2 = None;
            assert!(matches!(
                t.right_neighbors(left),
                Err(SolidError::InvalidInput {
                    operation: "geom::tree::Tree::right_neighbors",
                    reason: "tree node links are cyclic",
                })
            ));
        }
    }

    #[test]
    fn propagate_marks_and_classes() {
        let (mut t, [root, l, _, lb, lt, _, _]) = grid();
        for (id, face) in [(lb, 3), (lt, 3)] {
            if let NodeData::Surface(a) = &mut t.node_mut(id).unwrap().data {
                a.is_marked = true;
                a.node_class = NodeClass::Inside;
                a.face = Some(face);
            }
        }
        t.propagate_to_parents(lb).unwrap();
        let la = t.surface_aux(l, "t").unwrap();
        assert!(la.is_marked);
        assert_eq!(la.node_class, NodeClass::Inside);
        assert_eq!(la.face, Some(3));
        let ra = t.surface_aux(root, "t").unwrap();
        assert!(!ra.is_marked);
        assert_eq!(ra.node_class, NodeClass::Unknown);
    }

    #[test]
    fn bezier_patch_and_owner() {
        let (mut t, [root, ..]) = grid();
        let none = |_: NodeId| -> Result<Option<i32>> { Ok(None) };
        let nurb = |s: &u32| -> Result<Option<i32>> { Ok(Some(100 + *s as i32)) };
        assert_eq!(t.first_bezier_patch(root, none, nurb).unwrap(), None);
        t.set_owner_object(Some(TreeOwner::SurfaceCache));
        assert_eq!(t.owner_object().unwrap(), None);
        t.set_owner_surface(Some(5));
        assert_eq!(t.owner_object().unwrap(), Some(5));
        assert_eq!(t.first_bezier_patch(root, none, nurb).unwrap(), None);
        t.node_mut(root).unwrap().aux_type = AuxDataType::BezierSurface;
        let patch = |n: NodeId| -> Result<Option<i32>> { Ok(Some(n.0 as i32)) };
        assert_eq!(
            t.first_bezier_patch(root, patch, nurb).unwrap(),
            Some(root.0 as i32)
        );
        t.set_owner_object(Some(TreeOwner::BrepCache));
        assert_eq!(t.owner_object().unwrap(), None);
    }

    #[test]
    fn optional_proof_point_tree_keeps_exact_constructor_and_declines_before_allocation() {
        let point = Point3::new(2.0, -3.0, 4.0);
        let ordinary = Tree::<u64>::from_point(point, 0.125, false);
        let work = ProofWork::new(16_000);
        let observed = Tree::<u64>::from_point_with_work(point, 0.125, false, Some(&work)).unwrap();
        assert_eq!(format!("{ordinary:?}"), format!("{observed:?}"));
        assert!(!work.is_disabled());
        let short = ProofWork::new(100);
        assert!(matches!(
            Tree::<u64>::from_point_with_work(point, 0.125, false, Some(&short)),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(short.is_disabled());
        let ordinary_companion =
            Tree::<u64>::from_point_with_work(point, 0.125, false, None).unwrap();
        assert_eq!(format!("{ordinary:?}"), format!("{ordinary_companion:?}"));
    }

    #[test]
    fn query_point_trees_reserve_nodes_and_optional_lists_before_shared_construction() {
        let point = Point3::new(2.0, -3.0, 4.0);
        for with_list in [false, true] {
            let ordinary = Tree::<u64>::from_point(point, 0.125, with_list);
            let work = ProofWork::new(16_000);
            let query =
                Tree::<u64>::from_point_with_work(point, 0.125, with_list, Some(&work)).unwrap();
            assert_eq!(format!("{ordinary:?}"), format!("{query:?}"));
            assert_eq!(query.nodes.len(), 1);
            assert!(query.nodes.capacity() >= 1);
            assert_eq!(query.lists.len(), usize::from(with_list));
            assert!(!work.is_disabled());
            let short = ProofWork::new(100);
            assert!(matches!(
                Tree::<u64>::from_point_with_work(point, 0.125, with_list, Some(&short)),
                Err(SolidError::OutOfFuel { .. })
            ));
            assert!(short.is_disabled());
        }
    }

    #[test]
    fn spatial_tree_insert_split_and_objects_in_box_preserve_all_items() {
        let root_box = ext([0.0; 3], [64.0; 3]);
        let mut tree: Tree<usize> = Tree::new_spatial(&root_box);
        let mut boxes = Vec::new();
        for i in 0..64usize {
            let x = (i % 8) as f64 * 8.0;
            let y = ((i / 8) % 8) as f64 * 8.0;
            let b = ext([x + 0.5, y + 0.5, 0.5], [x + 7.5, y + 7.5, 7.5]);
            boxes.push(b);
            tree.add_to_spatial_tree(&b, Some(i), NodeGeomType::Default)
                .unwrap();
        }
        assert!(tree.all_tree_nodes().len() > 1, "expected spatial splits");
        assert_eq!(tree.object_list().unwrap().len(), 64);

        let query = ext([10.0, 10.0, 0.0], [35.0, 45.0, 10.0]);
        let mut got: Vec<usize> = tree
            .objects_in_box(&query)
            .unwrap()
            .into_iter()
            .flatten()
            .collect();
        got.sort_unstable();
        let expected: Vec<usize> = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.are_disjoint(&query, 0.0))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(got, expected);

        // Mutating the root's aux_type away from ObjectList must prevent splitting without
        // mutating split links or detaching objects.
        let mut bad: Tree<usize> = Tree::new_spatial(&root_box);
        let root_id = bad.top_id("test").unwrap();
        bad.node_mut(root_id).unwrap().aux_type = AuxDataType::None;
        let mut split_err = None;
        for i in 0..16usize {
            let b = ext([0.0, 0.0, 0.0], [64.0, 64.0, 64.0]);
            if let Err(e) = bad.add_to_spatial_tree(&b, Some(i), NodeGeomType::Default) {
                split_err = Some(e);
                break;
            }
        }
        assert!(matches!(split_err, Some(SolidError::InvalidInput { .. })));
        assert_eq!(bad.all_tree_nodes().len(), 1);
        assert!(bad.node(root_id).unwrap().list_head().is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
