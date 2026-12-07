
    use super::*;
    use crate::geom::extent3d::Extent3d;
    use crate::geom::polar_box::PolarBox;
    use crate::geom::pseudo_box::PseudoBox;

    /// A cache whose tree the caller has not built is the caller's state, refused with
    /// upstream's `SM_ERR`.
    #[test]
    fn a_fetched_cache_without_its_tree_is_not_set_up() {
        let k = Kernel::default();
        let surface = Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::new());
        let cache = SurfaceCache::new(
            surface.clone(),
            Extent2d::new(),
            crate::surface::surface_cache::SurfaceCacheOptions::default(),
        );
        let mut tracer = RayTracer::new(grid(), 1.0e-6, 1.0e-9);
        let e = tracer
            .add_surface_with_fetched_cache(&k, &surface, cache)
            .unwrap_err();
        assert_eq!(e.intersect_failure(), Some(&IntersectFailure::NotSetUp));
        assert_eq!(crate::error::upstream_status(&e), Some(SM_ERR));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    fn grid() -> Grid<usize> {
        let bbox = Extent3d::from_bounds(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        Grid::new(&bbox, [2, 2, 2]).unwrap()
    }

    /// A poly B-rep of horizontal squares `[2, 8] x [2, 8]` at the heights `zs`, wound
    /// counter-clockwise seen from above, and their faces.
    fn stacked_squares(k: &Kernel, zs: &[f64]) -> (PolyBrep, Vec<PolyFaceId>) {
        let mut b = PolyBrep::new(k, 1.0e-5);
        let r = b.add_region().unwrap();
        let s = b.add_shell(r).unwrap();
        let mut faces = Vec::new();
        for &z in zs {
            let f = b.add_face(k, s, 1.0e-5, None).unwrap();
            let pts = [
                Vec3::new(2.0, 2.0, z),
                Vec3::new(8.0, 2.0, z),
                Vec3::new(8.0, 8.0, z),
                Vec3::new(2.0, 8.0, z),
            ];
            let vs: Vec<_> = pts
                .iter()
                .map(|&p| b.add_vertex(k, p, 1.0e-5).unwrap())
                .collect();
            let l = b.start_poly_edge_loop(f).unwrap();
            for j in 0..4 {
                b.add_poly_edge(k, l, 1.0e-5, pts[j], pts[(j + 1) % 4], vs[j])
                    .unwrap();
            }
            b.finish_poly_edge_loop(l).unwrap();
            faces.push(f);
        }
        (b, faces)
    }

    /// Adds `brep` to `tracer` with an empty notification environment.
    fn add_poly<'s>(k: &Kernel, tracer: &mut RayTracer<'s>, brep: &'s mut PolyBrep) {
        use crate::geom::a_object::CacheStore;
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::query::poly::PolyObjectKind;
        let mut records: BTreeMap<ObjectKey, crate::topology::topology::Topology> = BTreeMap::new();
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
        tracer
            .add_poly_brep_to_grid(k, brep, &mut env, 1.0e-3)
            .unwrap();
    }

    #[test]
    fn a_poly_brep_adds_one_polygon_element_per_surface_tree_leaf() {
        let k = Kernel::default();
        let (mut b, _) = stacked_squares(&k, &[2.0, 6.0]);
        let mut tracer = RayTracer::new(grid(), 1.0e-6, 1.0e-9);
        add_poly(&k, &mut tracer, &mut b);
        assert_eq!(tracer.poly_brep_count(), 1);
        let elements = tracer.poly_elements.len();
        assert!(elements >= 1);
        let tree = tracer.poly_breps[0].cache.surface_tree().unwrap();
        let leaves = tree
            .all_tree_nodes()
            .into_iter()
            .filter(|&n| tree.node(n).unwrap().child1.is_none())
            .count();
        assert_eq!(elements, leaves);
    }

    #[test]
    fn a_ray_hits_the_nearest_poly_face() {
        let k = Kernel::default();
        let (mut b, faces) = stacked_squares(&k, &[2.0, 6.0]);
        let mut tracer = RayTracer::new(grid(), 1.0e-6, 1.0e-9);
        add_poly(&k, &mut tracer, &mut b);
        let hit = tracer
            .fire_ray(
                &k,
                Vec3::new(5.0, 5.0, 9.5),
                Vec3::new(0.0, 0.0, -1.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(hit.hits_something);
        let s = &hit.solution;
        assert_eq!(s.solution_type, SolutionType::SingleValue);
        assert_eq!(s.num_variables, 1);
        assert_eq!(s.num_objects, 1);
        assert_eq!(s.objects[0], Some(RayObject::PolyFace(0, faces[1])));
        assert_eq!(s.objects[1], Some(RayObject::PolyFace(0, faces[1])));
        assert_eq!(
            s.start.parameters[..9],
            [3.5, BIG_DOUBLE, BIG_DOUBLE, 5.0, 5.0, 6.0, 0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn a_poly_face_behind_the_ray_start_is_not_hit() {
        let k = Kernel::default();
        let (mut b, faces) = stacked_squares(&k, &[2.0, 6.0]);
        let mut tracer = RayTracer::new(grid(), 1.0e-6, 1.0e-9);
        add_poly(&k, &mut tracer, &mut b);
        let hit = tracer
            .fire_ray(
                &k,
                Vec3::new(5.0, 5.0, 4.0),
                Vec3::new(0.0, 0.0, -1.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(hit.hits_something);
        assert_eq!(
            hit.solution.objects[0],
            Some(RayObject::PolyFace(0, faces[0]))
        );
        assert_eq!(hit.solution.start.parameters[0], 2.0);
    }

    #[test]
    fn rays_outside_or_along_the_poly_faces_hit_nothing() {
        let k = Kernel::default();
        let (mut b, _) = stacked_squares(&k, &[2.0, 6.0]);
        let mut tracer = RayTracer::new(grid(), 1.0e-6, 1.0e-9);
        add_poly(&k, &mut tracer, &mut b);
        // through the faces' planes outside the squares
        let miss = tracer
            .fire_ray(
                &k,
                Vec3::new(9.0, 5.0, 9.5),
                Vec3::new(0.0, 0.0, -1.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(!miss.hits_something);
        // parallel to the faces, between them
        let along = tracer
            .fire_ray(
                &k,
                Vec3::new(0.5, 5.0, 4.0),
                Vec3::new(1.0, 0.0, 0.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(!along.hits_something);
        // stopped before the first face
        let short = tracer
            .fire_ray(&k, Vec3::new(5.0, 5.0, 9.5), Vec3::new(0.0, 0.0, -1.0), 3.0)
            .unwrap();
        assert!(!short.hits_something);
    }

    #[test]
    fn hit_any_thing_stops_at_a_poly_hit() {
        let k = Kernel::default();
        let (mut b, faces) = stacked_squares(&k, &[2.0, 6.0]);
        let mut tracer = RayTracer::new(grid(), 1.0e-6, 1.0e-9);
        tracer.hit_any_thing = true;
        add_poly(&k, &mut tracer, &mut b);
        let hit = tracer
            .fire_ray(
                &k,
                Vec3::new(5.0, 5.0, 9.5),
                Vec3::new(0.0, 0.0, -1.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(hit.hits_something);
        assert!(faces
            .iter()
            .any(|&f| hit.solution.objects[0] == Some(RayObject::PolyFace(0, f))));
    }

    #[test]
    fn convert_to_parameter_delta_projects_on_the_tangent() {
        let d = convert_to_parameter_delta(Vec3::new(2.0, 0.0, 0.0), Vec3::new(3.0, 4.0, 0.0));
        assert!((d - 1.5).abs() < 1e-15);
        assert_eq!(
            convert_to_parameter_delta(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0)),
            0.0
        );
    }

    #[test]
    fn constructor_sets_the_solver_like_upstream() {
        let mut t = RayTracer::new(grid(), 1e-4, 1e-8);
        let s = t.solver();
        assert!(s.ray_fire && s.have_t_min_t_max);
        assert_eq!(s.distance_tolerance, 1e-4);
        assert_eq!(s.ray_accuracy, 1e-8);
        assert_eq!(s.line_interval, Extent1d::from_raw(0.0, 1.0e10));
        assert_eq!(s.d3d_tolerance, 0.0);
        t.set_solver_tolerance(0.5);
        assert_eq!(t.solver().d3d_tolerance, 0.5);
    }

    #[test]
    fn a_ray_that_misses_the_grid_hits_nothing() {
        let k = &Kernel::default();
        let mut t = RayTracer::new(grid(), 1e-4, 1e-8);
        let r = t
            .fire_ray(
                k,
                Vec3::new(-5.0, 20.0, 5.0),
                Vec3::new(1.0, 0.0, 0.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(!r.hits_something);
        assert!(r.grid_elements.is_empty());
    }

    #[test]
    fn a_ray_through_an_empty_grid_walks_out() {
        let k = &Kernel::default();
        let mut t = RayTracer::new(grid(), 1e-4, 1e-8);
        let r = t
            .fire_ray(
                k,
                Vec3::new(-5.0, 5.0, 5.0),
                Vec3::new(1.0, 0.0, 0.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(!r.hits_something);
    }

    #[test]
    fn a_leaf_the_ray_cannot_reach_is_rejected_before_the_solver() {
        let k = &Kernel::default();
        let plane = Surface::from(crate::surface::plane::Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
        ));
        let mut t = RayTracer::new(grid(), 1e-4, 1e-8);
        let s = t.register_surface(&plane);
        // a pseudo box far from the ray: the solver returns before LocalLineIntersect
        let far = Extent3d::from_bounds(0.0, 0.0, 8.0, 10.0, 10.0, 9.0);
        let leaf = SurfaceGridElement {
            surface: s,
            uv_domain: Extent2d::from_bounds(0.0, 0.0, 10.0, 10.0),
            bbox: far,
            pseudo_box: PseudoBox::from_extent3d(&far),
            polar_box: PolarBox::from_vector(Vec3::new(0.0, 0.0, 1.0)),
            mid_point: Vec3::new(5.0, 5.0, 8.5),
            mid_du: Vec3::new(1.0, 0.0, 0.0),
            mid_dv: Vec3::new(0.0, 1.0, 0.0),
            mid_normal: Vec3::new(0.0, 0.0, 1.0),
        };
        t.grid_mut().add_surface_element(leaf, &far).unwrap();
        let r = t
            .fire_ray(
                k,
                Vec3::new(-5.0, 5.0, 1.0),
                Vec3::new(1.0, 0.0, 0.0),
                BIG_DOUBLE,
            )
            .unwrap();
        assert!(!r.hits_something);
    }

    #[test]
    fn adding_a_surface_expands_it_into_surface_leaves() {
        let plane = Surface::from(crate::surface::plane::Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let mut t = RayTracer::new(grid(), 1e-4, 1e-8);
        t.add_surface_to_grid(&Kernel::default(), &plane).unwrap();
        let leaves: Vec<_> = t
            .grid_mut()
            .elements()
            .iter()
            .filter_map(|e| match e.item() {
                GridItem::Surface(leaf) => Some(leaf),
                _ => None,
            })
            .collect();
        assert!(!leaves.is_empty());
        assert!(leaves.iter().all(|l| l.surface == 0));
        // a plane's normals are one vector: the leaf's polar box has it
        assert!(leaves
            .iter()
            .all(|l| l.polar_box.state() == crate::geom::polar_box::PolarBoxState::SinglePoint));
    }

    #[test]
    fn a_face_owned_surface_needs_the_trimmed_cache_of_its_face() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        let mut plane = Surface::from(crate::surface::plane::Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        plane.set_owner(Some(ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(1),
        }));
        let mut t = RayTracer::new(grid(), 1e-4, 1e-8);
        assert!(matches!(
            t.add_surface_to_grid(&Kernel::default(), &plane),
            Err(SolidError::Unported { .. })
        ));
        // nothing was added: upstream's leaves would be the trimmed ones
        assert!(t.surfaces().is_empty());
        assert!(t.grid_mut().elements().is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
