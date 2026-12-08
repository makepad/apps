
    use super::*;
    use crate::geom::polar_box::PolarBoxState;
    use crate::geom::vector2d::{Point2, Vec2};
    use crate::kernel::Kernel;
    use crate::nurbs::b_spline_surface::p1::SurfParamType;
    use crate::surface::plane::Plane;
    use crate::surface::surface::p2::surface_cache;
    use crate::surface::surface::Surface;
    use crate::surface::surface_cache::SurfaceCache;

    fn unit_grid(n: usize) -> Grid<u32> {
        let bbox = Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        Grid::new(&bbox, [n, n, n]).unwrap()
    }

    #[test]
    fn construction() {
        let bbox = Extent3d::from_bounds(0.0, 0.0, 0.0, 2.0, 4.0, 6.0);
        let g: Grid<u32> = Grid::new(&bbox, [2, 4, 3]).unwrap();
        assert_eq!(g.voxel_size(), Vec3::new(1.0, 1.0, 2.0));
        assert_eq!(g.voxel_tolerance(), EFF_ZERO_SQRT * 3.0 / 100.0);
        assert!(g.voxel([1, 3, 2]).is_ok());
        assert!(g.voxel([2, 0, 0]).is_err());
        assert!(Grid::<u32>::new(&bbox, [0, 1, 1]).is_err());
        assert!(Grid::<u32>::new(&bbox, [usize::MAX, 2, 1]).is_err());
    }

    /// Fuzz regression (geom.grid fuzz09254): with voxels of size ~1e299 the
    /// plane parameters reach `SM_BIG_DOUBLE` and the walk picks an axis that does
    /// not move; upstream loops forever, the port stops with an error.
    #[test]
    fn stalled_walk_is_an_error() {
        let bbox = Extent3d::from_bounds(-1e-4, -1e-4, -1e-4, 1e300, 1.0001, 1.0001);
        let mut g: Grid<u32> = Grid::new(&bbox, [10, 10, 10]).unwrap();
        let start = Point3::new(1.000003, 0.5, 0.5);
        assert!(!g.setup_3ddda(start, Vec3::new(1.0, 0.0, 0.0)).unwrap());
        assert!(matches!(
            g.step_3ddda(1e20),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn voxel_address_and_box() {
        let g = unit_grid(4);
        assert_eq!(
            g.voxel_address(Point3::new(0.3, 0.6, 0.99)),
            ([1, 2, 3], false)
        );
        assert_eq!(
            g.voxel_address(Point3::new(1.0, 1.0, 1.0)),
            ([3, 3, 3], false)
        );
        assert_eq!(
            g.voxel_address(Point3::new(-5.0, 2.0, 0.5)),
            ([0, 3, 2], true)
        );
        let b = g.voxel_bbox([1, 2, 3]);
        assert_eq!(b.min(), Point3::new(0.25, 0.5, 0.75));
        assert_eq!(b.max(), Point3::new(0.5, 0.75, 1.0));
    }

    #[test]
    fn find_and_add() {
        let mut g = unit_grid(4);
        let b = Extent3d::from_bounds(0.1, 0.1, 0.1, 0.4, 0.2, 0.1);
        assert_eq!(g.find_voxels_in_box(&b), vec![[0, 0, 0], [1, 0, 0]]);
        let id = g.add_element(ElementSource::UserData(7), &b).unwrap();
        assert_eq!(g.voxel([1, 0, 0]).unwrap().grid_elements(), Some(&[id][..]));
        assert_eq!(g.voxel([2, 0, 0]).unwrap().grid_elements(), None);
        assert_eq!(g.element(id).unwrap().type_code(), USER_GRID_ELEMENT_TYPE);
        assert_eq!(g.element(id).unwrap().item(), GridItem::User(7));

        let h = g
            .add_hierarchy_element(HierarchyElement::new(0.01), &b)
            .unwrap();
        let he = g.hierarchy_element(h).unwrap();
        assert_eq!(he.grid_element().item(), GridItem::Hierarchy(Some(h)));
        assert_eq!(he.grid_element().bounding_box().min().x, 0.1 - 0.01);
        // a base-class element fails before the cache is touched
        let k = &Kernel::default();
        let mut cache = plane_cache(k, Some(3));
        assert!(matches!(
            g.expand_hierarchy(k, h, &mut cache),
            Err(e) if e.upstream_status() == Some(crate::error::SM_ERR)
        ));
        assert!(matches!(
            g.expand_hierarchy(k, HierarchyId(99), &mut cache),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    fn unit_plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn plane_cache(k: &Kernel, handle: Option<u32>) -> SurfaceCache<u32> {
        surface_cache(k, &unit_plane(), handle).unwrap()
    }

    /// The box of the cache's top node and the ids of its lowest Bezier leaves.
    fn top_box_and_leaves(k: &Kernel, cache: &mut SurfaceCache<u32>) -> (Extent3d, Vec<NodeId>) {
        let tree = cache.get_tree(k).unwrap().clone();
        let top_box = tree.node(tree.top_node().unwrap()).unwrap().bbox;
        let leaves = tree
            .all_tree_nodes()
            .into_iter()
            .filter(|&n| {
                let node = tree.node(n).unwrap();
                node.aux_type == AuxDataType::BezierSurface
                    && node.child1.is_none_or(|c| {
                        tree.node(c).unwrap().aux_type != AuxDataType::BezierSurface
                    })
            })
            .collect();
        (top_box, leaves)
    }

    fn surface_leaves(g: &Grid<u32>) -> Vec<(ElementId, SurfaceGridElement<u32>)> {
        g.elements()
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e.item() {
                GridItem::Surface(leaf) => Some((ElementId(i), leaf)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn expanding_a_surface_hierarchy_adds_its_leaves() {
        let k = &Kernel::default();
        let mut g = unit_grid(4);
        let mut cache = plane_cache(k, Some(3));
        let (top_box, leaves) = top_box_and_leaves(k, &mut cache);
        let h = g
            .add_hierarchy_element(HierarchyElement::new_surface(3, 0.05), &top_box)
            .unwrap();
        g.expand_hierarchy(k, h, &mut cache).unwrap();

        let added = surface_leaves(&g);
        assert!(!leaves.is_empty());
        assert_eq!(added.len(), leaves.len());
        for (id, leaf) in added {
            // the owner object of the node, not the hierarchy element's index
            assert_eq!(leaf.surface, 3);
            // the leaf keeps the node box, the grid element has it grown
            let mut grown = leaf.bbox;
            grown.expand_absolute(0.05);
            assert_eq!(g.element(id).unwrap().bounding_box(), &grown);
            assert_ne!(leaf.bbox, grown);
            // a plane's normals are one vector
            assert_eq!(leaf.polar_box.state(), PolarBoxState::SinglePoint);
            assert!((leaf.mid_normal.z.abs() - 1.0).abs() < 1e-12);
            assert!(leaf.uv_domain.contains_point(Point2::new(0.5, 0.5), 0.0));
        }
    }

    /// Upstream `Init` reads a node of an existing tree: it never fetches (so never
    /// builds or, for a face-owned surface, rebuilds) the tree. Only `ExpandHierarchy`
    /// does, once.
    #[test]
    fn init_reads_the_tree_and_never_builds_it() {
        use crate::surface::surface_cache::SurfaceCacheOptions;
        let k = &Kernel::default();
        let mut g = unit_grid(4);
        // a cache whose tree is not built (a node can only come from a built tree)
        let mut cache = SurfaceCache::<u32>::new(
            unit_plane(),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            SurfaceCacheOptions::default(),
        );
        cache.set_surface_handle(Some(3));
        assert!(cache.tree().is_none());
        let b = Extent3d::from_bounds(0.1, 0.1, 0.1, 0.4, 0.2, 0.1);
        assert!(matches!(
            g.add_surface_node(k, &mut cache, NodeId(0), &b),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(cache.tree().is_none());
        assert!(g.elements().is_empty());
    }

    #[test]
    fn a_cache_of_another_surface_is_rejected() {
        let k = &Kernel::default();
        let mut g = unit_grid(4);
        let mut cache = plane_cache(k, Some(3));
        let (top_box, _) = top_box_and_leaves(k, &mut cache);
        let h = g
            .add_hierarchy_element(HierarchyElement::new_surface(3, 0.0), &top_box)
            .unwrap();
        let mut other = plane_cache(k, Some(4));
        assert!(matches!(
            g.expand_hierarchy(k, h, &mut other),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(g.elements().is_empty());
    }

    #[test]
    fn add_surface_node_makes_the_leaf_from_the_node() {
        let k = &Kernel::default();
        let mut g = unit_grid(4);
        let mut cache = plane_cache(k, Some(3));
        let (_, leaves) = top_box_and_leaves(k, &mut cache);
        let node = *leaves.first().unwrap();
        let node_box = cache.tree().unwrap().node(node).unwrap().bbox;
        let id = g.add_surface_node(k, &mut cache, node, &node_box).unwrap();
        let e = g.element(id).unwrap();
        assert_eq!(e.type_code(), SURFACE_GRID_ELEMENT_TYPE);
        assert_eq!(e.bounding_box(), &node_box);
        let GridItem::Surface(leaf) = e.item() else {
            panic!("not a surface element")
        };
        assert_eq!(leaf.surface, 3);
        assert_eq!(leaf.bbox, node_box);
        // the sphere bound and voxel lists are those of `register_element`
        let mid = node_box.sphere_bound();
        assert_eq!(e.sphere_center(), mid.center);
        let (v, _) = g.voxel_address(node_box.min());
        assert!(g.voxel(v).unwrap().grid_elements().unwrap().contains(&id));
    }

    #[test]
    fn add_surface_node_rejects_what_has_no_patch() {
        let k = &Kernel::default();
        let mut g = unit_grid(4);
        let mut cache = plane_cache(k, Some(3));
        let b = Extent3d::from_bounds(0.1, 0.1, 0.1, 0.4, 0.2, 0.1);
        // a node of the tree that is not a Bezier patch node (upstream casts it
        // anyway and reads garbage): splitting a node with `only_aux_data` makes
        // `SM_AD_AUX_DATA` children
        let top = cache.get_tree(k).unwrap().top_node().unwrap();
        cache.set_subdivision_handles(Some(|n| 100 + n as u32));
        cache
            .subdivide_node(k, top, SurfParamType::U, true)
            .unwrap();
        let aux = cache.tree().unwrap().node(top).unwrap().child1.unwrap();
        assert_eq!(
            cache.tree().unwrap().node(aux).unwrap().aux_type,
            AuxDataType::AuxData
        );
        assert!(matches!(
            g.add_surface_node(k, &mut cache, aux, &b),
            Err(SolidError::InvalidInput { .. })
        ));
        // a node the tree does not have
        assert!(matches!(
            g.add_surface_node(k, &mut cache, NodeId(usize::MAX), &b),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(g.elements().is_empty());
        // a cache without a surface handle: the node has no owner object
        // (upstream `SM_ASSERT`)
        let mut anonymous = plane_cache(k, None);
        let (_, leaves) = top_box_and_leaves(k, &mut anonymous);
        assert!(matches!(
            g.add_surface_node(k, &mut anonymous, leaves[0], &b),
            Err(e) if e.upstream_status() == Some(crate::error::SM_ERR)
        ));
        assert!(g.elements().is_empty());
    }

    #[test]
    fn expand_hierarchy_over_a_tree() {
        use crate::geom::tree::{SurfaceAux, TreeNode};
        let mut g = unit_grid(4);
        let mut t: Tree<u32> = Tree::new(None);
        let mk = |t: &mut Tree<u32>, parent, aux_type, class, bbox| {
            t.add_node(TreeNode {
                parent,
                aux_type,
                bbox,
                data: NodeData::Surface(SurfaceAux {
                    node_class: class,
                    ..SurfaceAux::default()
                }),
                ..TreeNode::new()
            })
        };
        let left = Extent3d::from_bounds(0.1, 0.1, 0.1, 0.2, 0.2, 0.2);
        let right = Extent3d::from_bounds(0.6, 0.6, 0.6, 0.7, 0.7, 0.7);
        let all = Extent3d::from_bounds(0.1, 0.1, 0.1, 0.7, 0.7, 0.7);
        let root = mk(
            &mut t,
            None,
            AuxDataType::BezierSurface,
            NodeClass::Unknown,
            all,
        );
        let a = mk(
            &mut t,
            Some(root),
            AuxDataType::BezierSurface,
            NodeClass::Inside,
            left,
        );
        let b = mk(
            &mut t,
            Some(root),
            AuxDataType::BezierSurface,
            NodeClass::Outside,
            right,
        );
        t.node_mut(root).unwrap().child1 = Some(a);
        t.node_mut(root).unwrap().child2 = Some(b);
        t.set_top_node(Some(root));

        let base = g
            .add_hierarchy_element(HierarchyElement::new(0.0), &all)
            .unwrap();
        assert!(g
            .expand_hierarchy_with(base, &t, |_, _| unreachable!())
            .is_err());

        let h = g
            .add_hierarchy_element(HierarchyElement::new_surface(9, 0.05), &all)
            .unwrap();
        let mut seen = Vec::new();
        g.expand_hierarchy_with(h, &t, |s, n| {
            seen.push((s, n));
            Ok(SurfaceGridElement {
                surface: s,
                uv_domain: Extent2d::default(),
                bbox: left,
                pseudo_box: PseudoBox::default(),
                polar_box: PolarBox::default(),
                mid_point: Vec3::ZERO,
                mid_du: Vec3::ZERO,
                mid_dv: Vec3::ZERO,
                mid_normal: Vec3::ZERO,
            })
        })
        .unwrap();
        // the root has a Bezier first child, the right leaf is outside
        assert_eq!(seen, vec![(9, a)]);
        let mut grown = left;
        grown.expand_absolute(0.05);
        let e = g.voxel([0, 0, 0]).unwrap().grid_elements().unwrap();
        let last = *e.last().unwrap();
        assert_eq!(g.element(last).unwrap().bounding_box(), &grown);
    }

    #[test]
    fn ray_walk() {
        let mut g = unit_grid(4);
        let near = Extent3d::from_bounds(0.6, 0.45, 0.45, 0.7, 0.55, 0.55);
        let far = Extent3d::from_bounds(0.1, 0.4, 0.4, 0.2, 0.6, 0.6);
        let a = g.add_element(ElementSource::UserData(1), &far).unwrap();
        let b = g.add_element(ElementSource::UserData(2), &near).unwrap();
        // Ray along -x through the middle.
        assert!(!g
            .setup_3ddda(Point3::new(2.0, 0.5, 0.5), Vec3::new(-1.0, 0.0, 0.0))
            .unwrap());
        assert_eq!(g.dda().ray_t, 1.0);
        assert_eq!(g.dda().address, [3, 2, 2]);
        let h = g.step_3ddda(BIG_DOUBLE).unwrap();
        assert!(!h.exited_grid);
        assert_eq!(h.elements, vec![b]);
        assert!((h.min_distances[0] - 1.3).abs() < 1e-12);
        // The last voxel's hits come back together with the exit.
        let h = g.step_3ddda(BIG_DOUBLE).unwrap();
        assert!(h.exited_grid);
        assert_eq!(h.elements, vec![a]);
        assert!(g.step_3ddda(BIG_DOUBLE).is_err());

        // Misses and bad directions.
        assert!(g
            .setup_3ddda(Point3::new(2.0, 2.0, 2.0), Vec3::new(1.0, 0.0, 0.0))
            .unwrap());
        assert!(g
            .setup_3ddda(Point3::ZERO, Vec3::new(1e-7, 0.0, 0.0))
            .is_err());
    }

    #[test]
    fn insertion_order() {
        let mut h = StepHits::default();
        insertion_sort(ElementId(0), 2.0, 3.0, &mut h);
        insertion_sort(ElementId(1), 1.0, 3.0, &mut h);
        insertion_sort(ElementId(2), 2.0, 4.0, &mut h);
        assert_eq!(h.elements, vec![ElementId(1), ElementId(0), ElementId(2)]);
        assert_eq!(h.max_distances, vec![3.0, 3.0, 4.0]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
