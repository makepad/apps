
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::geom::vector2d::Vec2;
    use crate::math::det;
    use crate::surface::plane::p1::Plane;

    fn unit_plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    #[test]
    fn rejects_missing_surface_and_out_of_domain_parameters() {
        let k = Kernel::default();
        let s = unit_plane();
        let bad = |r: Result<Point3>| matches!(r, Err(SolidError::InvalidInput { .. }));
        assert!(bad(evaluate_surface_point(&k, None, Point2::new(0.5, 0.5))));
        assert!(bad(evaluate_surface_point(
            &k,
            Some(&s),
            Point2::new(1.5, 0.5)
        )));
        assert!(bad(evaluate_surface_point(
            &k,
            Some(&s),
            Point2::new(f64::NAN, 0.5)
        )));
        // the domain bounds are inside
        assert!(evaluate_surface_point(&k, Some(&s), Point2::new(1.0, 0.0)).is_ok());
    }

    #[test]
    fn bounding_box_lock_and_vertex_only_paths() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let v0 = b.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
        b.add_vertex(Point3::new(1.0, 2.0, 3.0)).unwrap();
        b.vertex_mut(v0).unwrap().tolerance = 0.5;

        let expanded = calculate_bounding_box(&k, &b, BoundingBoxOptions::default()).unwrap();
        assert_eq!(expanded.min().x, -0.5);
        let plain = BoundingBoxOptions {
            expand_by_zone_tol_3d: false,
            ..BoundingBoxOptions::default()
        };
        let bare = calculate_bounding_box(&k, &b, plain).unwrap();
        assert_eq!((bare.min().x, bare.max().z), (0.0, 3.0));
        assert_eq!(calculate_tight_bounding_box(&k, &b).unwrap(), bare);

        lock_bounding_box(&k, &mut b, false).unwrap();
        b.vertex_mut(v0).unwrap().point = Point3::new(-9.0, 0.0, 0.0);
        // the locked box is returned whatever the arguments; the tight box ignores it
        assert_eq!(calculate_bounding_box(&k, &b, plain).unwrap(), expanded);
        assert_eq!(calculate_tight_bounding_box(&k, &b).unwrap().min().x, -9.0);
        // relocking recomputes
        lock_bounding_box(&k, &mut b, true).unwrap();
        assert_eq!(calculate_bounding_box(&k, &b, plain).unwrap().min().x, -9.0);
        unlock_bounding_box(&mut b);
        assert_eq!(b.locked_bounding_box(), None);
        assert_eq!(calculate_bounding_box(&k, &b, plain).unwrap().min().x, -9.0);
    }

    /// The B-rep's loose box reuses the edge pass's curve boxes for its faces: it equals the
    /// box built as before, each face boxed on its own ([`qf1::calculate_bounding_box_in`]),
    /// on primitives whose faces are linear (box, cylinder) or not (sphere), with tolerances
    /// that make each entity's expansion count, expanded or not.
    #[test]
    fn the_loose_box_reusing_edge_boxes_is_the_box_of_each_face_on_its_own() {
        use crate::primitive::api_primitives::{create_box, create_cylinder, create_sphere};
        let mut k = Kernel::default();
        let origin = Point3::new(3.0, -2.0, 1.5);
        let mut breps = vec![
            create_box(&mut k, origin, 2.0, 3.0, 4.0).unwrap(),
            create_cylinder(&mut k, origin, 1.25, 5.0).unwrap(),
            create_sphere(&mut k, origin, 2.5).unwrap(),
        ];
        for b in &mut breps {
            for (i, e) in bp1::edges(b, None).unwrap().into_iter().enumerate() {
                b.edge_mut(e).unwrap().tolerance = 1e-3 * (1.0 + i as f64);
            }
            for (i, f) in bp1::faces(b, None).unwrap().into_iter().enumerate() {
                b.face_mut(f).unwrap().tolerance = 2e-3 * (1.0 + i as f64);
            }
        }
        for b in &breps {
            for expand in [true, false] {
                let opts = BoundingBoxOptions {
                    expand_by_zone_tol_3d: expand,
                    ..BoundingBoxOptions::default()
                };
                let grow = |bx: &mut Extent3d, tol: f64| {
                    if expand {
                        bx.expand_absolute(tol);
                    }
                };
                let mut before = Extent3d::new();
                for v in bp1::vertices(b, None).unwrap() {
                    let mut bx = Extent3d::from_point(vertex::point(b, v).unwrap());
                    grow(&mut bx, vertex::tolerance(b, v).unwrap());
                    before = before.union(&bx);
                }
                for e in bp1::edges(b, None).unwrap() {
                    if b.edge(e).unwrap().curve.is_some() {
                        let mut bx = qe::calculate_bounding_box(&k, b, e, NORMAL_BOX, false)
                            .unwrap()
                            .normal
                            .unwrap_or_default();
                        grow(&mut bx, edge::tolerance(b, e).unwrap());
                        before = before.union(&bx);
                    }
                }
                for f in bp1::faces(b, None).unwrap() {
                    let mut bx =
                        qf1::calculate_bounding_box_in(&k, &mut LazyBrep::from(b), f, false)
                            .unwrap();
                    grow(&mut bx, face::p2::tolerance(b, f).unwrap());
                    before = before.union(&bx);
                }
                assert_eq!(calculate_bounding_box(&k, b, opts).unwrap(), before);
            }
        }
    }

    #[test]
    fn classification_builds_the_cache_only_when_a_solve_needs_it() {
        let k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let query = BrepQuery::new(BrepIdentity::arena(BrepId::from_index(0)));
        let p = Point3::new(1.0, 2.0, 3.0);
        // one region: no ray fire, no cache (as upstream)
        let pc = query.point_3d_classify(&k, &mut b, p, 1e-6, false).unwrap();
        assert_eq!(pc.point_class(), PointClassType::Region);
        assert!(query.cache.get().is_none());
        // the boundary solve builds it; an empty B-rep has no boundary to hit
        let pc = query.point_3d_classify(&k, &mut b, p, 1e-6, true).unwrap();
        assert_eq!(pc.point_class(), PointClassType::Region);
        assert!(query.cache.get().is_some());

        let mut classifier = BrepClassifier::new(&b, BrepIdentity::arena(BrepId::from_index(0)));
        let pc = classifier.point_3d_classify(&k, p, 1e-6, true).unwrap();
        assert_eq!(pc.object(), b.infinite_region().map(EntityRef::Region));
    }

    #[test]
    fn classifier_fires_rays_on_a_copy_and_leaves_the_callers_brep_alone() {
        let k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        b.add_region_record(crate::topology::Region {
            in_brep: true,
            ..Default::default()
        })
        .unwrap();
        let before = format!("{b:?}");

        let mut classifier = BrepClassifier::new(&b, BrepIdentity::default());
        assert!(!classifier.has_copied());
        // two regions: the ray fire needs the B-rep mutable, so it works on a copy
        let _ = classifier.point_3d_classify(&k, Point3::new(1.0, 2.0, 3.0), 1e-6, false);
        assert!(classifier.has_copied());
        let copied: *const Brep = classifier.brep();
        let _ = classifier.point_3d_classify(&k, Point3::new(3.0, 2.0, 1.0), 1e-6, false);
        assert!(core::ptr::eq(classifier.brep(), copied), "copied once");
        assert_eq!(format!("{b:?}"), before);
    }

    /// A unit box from `create_box` without its UV trims (upstream's classification
    /// makes the ones its loop walks reach), and a query under the box's own keys
    /// (`notify_ref`, as `create_box` owns its geometry).
    fn box_without_trims(k: &mut Kernel) -> (Brep, BrepQuery<'static>) {
        fn keys(o: CacheObject) -> ObjectRef {
            use crate::topology::loopuse::notify_ref;
            match o {
                CacheObject::Edge(e) | CacheObject::Curve(e) => notify_ref(EntityRef::Edge(e)),
                CacheObject::Face(f) | CacheObject::Surface(f) => notify_ref(EntityRef::Face(f)),
                CacheObject::Vertex(v) => notify_ref(EntityRef::Vertex(v)),
                _ => notify_ref(EntityRef::Brep(BrepId::from_index(0))),
            }
        }
        fn no_owner(_: ObjectRef) -> Option<ObjectRef> {
            None
        }
        let mut b =
            crate::primitive::api_primitives::create_box(k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let uses: Vec<_> = b.edgeuses().ids().collect();
        for u in uses {
            b.edgeuse_mut(u).unwrap().uv_trim_curve = None;
        }
        let query = BrepQuery::new(BrepIdentity {
            brep_id: BrepId::from_index(0),
            keys: &keys,
            owner_of: &no_owner,
        });
        (b, query)
    }

    fn trim_count(b: &Brep) -> usize {
        b.edgeuses()
            .iter()
            .filter(|(_, u)| u.uv_trim_curve.is_some())
            .count()
    }

    #[test]
    fn ray_fires_make_missing_uv_trims_on_the_callers_brep() {
        let mut k = Kernel::default();
        let (mut b, query) = box_without_trims(&mut k);
        let solid = b
            .regions()
            .ids()
            .find(|&r| Some(r) != b.infinite_region())
            .map(EntityRef::Region);
        let inside = query
            .point_3d_classify(&k, &mut b, Point3::new(0.5, 0.5, 0.5), 1e-6, false)
            .unwrap();
        assert_eq!(inside.object(), solid);
        assert!(trim_count(&b) > 0, "the trims are made on the box itself");
    }

    /// A ray that enters a 100 mm cube 0.001 mm from a vertical edge and leaves 0.001 mm from
    /// the same edge: the entry point is not on the edge (it is 0.001 mm off it, far outside
    /// the edge's tolerance), so the hit is a hit on the face it enters, and the ray start is
    /// outside the cube. (The solve reports the nearest hit only here, so the hit is not moved
    /// onto the edge whatever tolerance the move is held to; that is covered where a ray meets
    /// two faces on an edge, `a_long_thin_elliptic_prism_faces_out_and_cuts_a_block`.)
    #[test]
    fn a_ray_entering_near_an_edge_hits_the_face() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 100.0, 100.0, 100.0)
                .unwrap();
        let query = BrepQuery::of_brep(&b);
        let outside = b.infinite_region();
        let start = Point3::new(-30.0, 30.001, 50.0);
        let direction = Vec3::new(1.0, -1.0, 0.0).unitize().unwrap();
        let hit = query
            .ray_fire_live(&k, &mut b, start, direction, 1e-6, None)
            .unwrap();
        assert_eq!(hit.region, outside, "the ray starts outside the cube");
        assert_eq!(
            hit.intersection.point_class(),
            PointClassType::Face,
            "{:?}",
            hit.intersection
        );
    }

    /// A ray along +x at y = 3, z = 10 crosses the side of the radius-5 cylinder about z at
    /// x = -4 and x = 4 (a 3-4-5 triangle): from x = -20 the first face hit is the side at
    /// (-4, 3, 10), 16 along the ray, its surface at the hit's (u, v) on the ray (within the
    /// B-rep's zone tolerance) and at that point;
    /// from the axis, the far side at 4; from x = 20 facing away, nothing. What is no ray is
    /// refused before any solve.
    #[test]
    fn the_first_face_a_ray_meets_is_the_nearer_of_its_hits() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let query = BrepQuery::of_brep(&b);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let ray = |o: Point3| Ray::new(o, x).unwrap();
        let near = query
            .first_face_hit(&k, &mut b, ray(Point3::new(-20.0, 3.0, 10.0)))
            .unwrap()
            .unwrap();
        assert!(
            near.point.distance(Point3::new(-4.0, 3.0, 10.0)) < 1e-9,
            "{near:?}"
        );
        assert!((near.distance - 16.0).abs() < 1e-9, "{near:?}");
        let surface = face::p2::surface(&b, near.face).unwrap().unwrap();
        let on = surface.evaluate_point(&k, near.uv).unwrap();
        let along = on - Point3::new(-20.0, 3.0, 10.0);
        let off_line = (along - x * along.dot(x)).length();
        let zone = brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize);
        assert!(off_line <= zone, "{on:?} is {off_line} off the ray");
        assert!(on.distance(Point3::new(-4.0, 3.0, 10.0)) < 1e-9, "{on:?}");
        let far = query
            .first_face_hit(&k, &mut b, ray(Point3::new(0.0, 3.0, 10.0)))
            .unwrap()
            .unwrap();
        assert!(
            far.point.distance(Point3::new(4.0, 3.0, 10.0)) < 1e-9,
            "{far:?}"
        );
        assert_eq!(far.face, near.face);
        assert_eq!(
            query
                .first_face_hit(&k, &mut b, ray(Point3::new(20.0, 3.0, 10.0)))
                .unwrap(),
            None
        );
        let refused = |r: Result<Ray>| matches!(r, Err(SolidError::InvalidInput { .. }));
        assert!(refused(Ray::new(Point3::ZERO, Vec3::ZERO)));
        assert!(refused(Ray::new(Point3::new(f64::NAN, 0.0, 0.0), x)));
        assert!(refused(Ray::new(
            Point3::ZERO,
            Vec3::new(0.0, f64::INFINITY, 0.0)
        )));
    }

    /// Every face a ray meets, nearest first: along +x at y = 3, z = 10 from x = -20 the
    /// radius-5 cylinder about z gives its side twice, at x = -4 (16 along) and x = 4 (24
    /// along), the first where `first_face_hit` lands; from the axis only x = 4; facing away,
    /// none. Up from (0.6, 0.8, -5) through the 10 x 10 x 10 box at (-5, -5, 0) and a sphere
    /// of radius 2 at (0, 0, 20), one B-rep of two lumps: the box's bottom (5) and top (15),
    /// then the sphere, 1 off its axis, at 25 -/+ sqrt(3).
    #[test]
    fn every_face_a_ray_meets_comes_nearest_first() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let along = |k: &Kernel, b: &mut Brep, o: Point3, d: Vec3| {
            face_hits(k, b, Ray::new(o, d).unwrap())
                .unwrap()
                .iter()
                .map(|h| (h.distance, h.point, h.face))
                .collect::<Vec<_>>()
        };
        let hits = along(&k, &mut b, Point3::new(-20.0, 3.0, 10.0), x);
        assert_eq!(hits.len(), 2, "{hits:?}");
        for (hit, (at, distance)) in hits.iter().zip([(-4.0, 16.0), (4.0, 24.0)]) {
            assert!((hit.0 - distance).abs() < 1e-9, "{hits:?}");
            assert!(
                hit.1.distance(Point3::new(at, 3.0, 10.0)) < 1e-9,
                "{hits:?}"
            );
        }
        let first = BrepQuery::of_brep(&b)
            .first_face_hit(
                &k,
                &mut b,
                Ray::new(Point3::new(-20.0, 3.0, 10.0), x).unwrap(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(first.face, hits[0].2);
        assert!(first.point.distance(hits[0].1) < 1e-9, "{first:?} {hits:?}");
        let hits = along(&k, &mut b, Point3::new(0.0, 3.0, 10.0), x);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!((hits[0].0 - 4.0).abs() < 1e-9, "{hits:?}");
        assert!(along(&k, &mut b, Point3::new(20.0, 3.0, 10.0), x).is_empty());
        let block = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let ball = crate::primitive::api_primitives::create_sphere(
            &mut k,
            Point3::new(0.0, 0.0, 20.0),
            2.0,
        )
        .unwrap();
        let mut two = crate::boolean::api_brep::boolean_union(&mut k, block, ball).unwrap();
        // 1 off the sphere's axis (0.6, 0.8), clear of its poles: sqrt(3) each side of z = 20
        let hits = along(
            &k,
            &mut two,
            Point3::new(0.6, 0.8, -5.0),
            Vec3::new(0.0, 0.0, 1.0),
        );
        assert_eq!(hits.len(), 4, "{hits:?}");
        let r = 3.0_f64.sqrt();
        for (hit, want) in hits.iter().zip([5.0, 15.0, 25.0 - r, 25.0 + r]) {
            assert!((hit.0 - want).abs() < 1e-9, "{hits:?}");
        }
    }

    /// A box's faces are crossed in closed form ([`plane_crossing`]): rays at slants through
    /// the cube [-5, 5]^3 enter and leave it where the slab method says, to 1e-9 along the
    /// ray, rays that miss it meet nothing, and rays through its edges and corners still meet
    /// each face there once (the boundary solve decides those).
    #[test]
    fn slanted_rays_cross_a_box_where_the_slabs_say() {
        let mut k = Kernel::default();
        let mut cube = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, -5.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let slabs = |o: Point3, d: Vec3| -> Option<(f64, f64)> {
            let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
            for (oc, dc) in [(o.x, d.x), (o.y, d.y), (o.z, d.z)] {
                if dc.abs() < 1e-12 {
                    if oc.abs() > 5.0 {
                        return None;
                    }
                    continue;
                }
                let (a, b) = ((-5.0 - oc) / dc, (5.0 - oc) / dc);
                lo = lo.max(a.min(b));
                hi = hi.min(a.max(b));
            }
            // (a ray touching an edge or corner, entering and leaving at one point, is a hit too:
            // `lo == hi`; only a ray clear of the box misses it)
            (lo <= hi + 1e-9).then_some((lo, hi))
        };
        let mut crossed = 0;
        for i in -8..=8 {
            for j in -8..=8 {
                let (a, c) = (f64::from(i) * 0.9, f64::from(j) * 0.7);
                for (o, d) in [
                    (Point3::new(-30.0, a, c), Vec3::new(1.0, 0.2, 0.1)),
                    (Point3::new(a, -30.0, c), Vec3::new(-0.3, 1.0, 0.25)),
                    (Point3::new(a, c, 30.0), Vec3::new(0.15, -0.2, -1.0)),
                ] {
                    let d = d * (1.0 / d.length());
                    let hits = face_hits(&k, &mut cube, Ray::new(o, d).unwrap()).unwrap();
                    match slabs(o, d) {
                        // (a ray through an edge or corner meets each face there: 2 or 3 at a point)
                        Some((enter, leave)) if leave - enter > 1e-6 => {
                            let first = hits.first().unwrap().distance;
                            let last = hits.last().unwrap().distance;
                            assert!(
                                (first - enter).abs() < 1e-9,
                                "{o:?} {d:?}: {hits:?} {enter}"
                            );
                            assert!((last - leave).abs() < 1e-9, "{o:?} {d:?}: {hits:?} {leave}");
                            crossed += 1;
                        }
                        Some(_) => {}
                        None => assert!(hits.is_empty(), "{o:?} {d:?}: {hits:?}"),
                    }
                }
            }
        }
        assert!(crossed > 200, "{crossed}");
    }

    /// A cylinder's side is crossed in closed form (`Cone::line_crossings`): slanted rays across
    /// the radius-5 cylinder about z (0 <= z <= 20) enter and leave its side where the circle
    /// says, to 1e-9; rays clear of it meet nothing; rays grazing it are left to the solves.
    #[test]
    fn slanted_rays_cross_a_cylinders_side_where_the_circle_says() {
        let mut k = Kernel::default();
        let mut tube =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let mut crossed = 0;
        for i in -70..=70 {
            let y = f64::from(i) * 0.1;
            for (o, d) in [
                (Point3::new(-30.0, y, 10.0), Vec3::new(1.0, 0.1, 0.05)),
                (Point3::new(y, -30.0, 4.0), Vec3::new(-0.2, 1.0, 0.1)),
            ] {
                let d = d * (1.0 / d.length());
                let hits = face_hits(&k, &mut tube, Ray::new(o, d).unwrap()).unwrap();
                // in the xy plane: |o + t d|^2 = 25
                let (a, b, c) = (
                    d.x * d.x + d.y * d.y,
                    2.0 * (o.x * d.x + o.y * d.y),
                    o.x * o.x + o.y * o.y - 25.0,
                );
                let disc = b * b - 4.0 * a * c;
                let nearest = (c + 25.0 - b * b / (4.0 * a)).max(0.0).sqrt();
                if (nearest - 5.0).abs() < 1e-3 {
                    continue;
                }
                if disc < 0.0 {
                    assert!(hits.is_empty(), "{o:?} {d:?}: {hits:?}");
                    continue;
                }
                let (t0, t1) = (
                    (-b - disc.sqrt()) / (2.0 * a),
                    (-b + disc.sqrt()) / (2.0 * a),
                );
                let inside = |t: f64| (0.0..=20.0).contains(&(o.z + t * d.z));
                assert!(
                    inside(t0) && inside(t1),
                    "the rays stay on the side: {o:?} {d:?}"
                );
                assert_eq!(hits.len(), 2, "{o:?} {d:?}: {hits:?}");
                assert!(
                    (hits[0].distance - t0).abs() < 1e-9 && (hits[1].distance - t1).abs() < 1e-9,
                    "{o:?} {d:?}: {hits:?} {t0} {t1}"
                );
                crossed += 1;
            }
        }
        assert!(crossed > 150, "{crossed}");
    }

    /// A hit placed inside its face by the face's own classifier ([`face_class`]) is one the
    /// B-rep's boundary solve places there too: for every hit of 676 rays each over a cylinder
    /// and over a box with a sphere on top (along and across the axes, through edges, seams
    /// and poles), [`BrepQuery::entity_at`] at the hit's point is its face, or an edge or a
    /// vertex of that face.
    #[test]
    fn every_hit_is_where_the_brep_boundary_solve_places_it() {
        let mut k = Kernel::default();
        let cylinder =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let block = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let ball = crate::primitive::api_primitives::create_sphere(
            &mut k,
            Point3::new(0.0, 0.0, 20.0),
            2.0,
        )
        .unwrap();
        let two = crate::boolean::api_brep::boolean_union(&mut k, block, ball).unwrap();
        for mut b in [cylinder, two] {
            let tolerance = brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize);
            let query = BrepQuery::of_brep(&b);
            let mut checked = 0;
            for i in -6..=6 {
                for j in -6..=6 {
                    let (a, c) = (f64::from(i), f64::from(j));
                    for (o, d) in [
                        (Point3::new(-30.0, a, 10.0 + c), Vec3::new(1.0, 0.0, 0.0)),
                        (Point3::new(a, c, -30.0), Vec3::new(0.0, 0.0, 1.0)),
                        (
                            Point3::new(a, -30.0, 20.0 + 0.5 * c),
                            Vec3::new(0.0, 1.0, 0.0),
                        ),
                        (Point3::new(a, c, 10.0), Vec3::new(1.0, 1.0, 0.5)),
                    ] {
                        for hit in face_hits(&k, &mut b, Ray::new(o, d).unwrap()).unwrap() {
                            let faces =
                                match query.entity_at(&k, &mut b, hit.point, tolerance).unwrap() {
                                    Some(EntityRef::Face(f)) => vec![f],
                                    Some(EntityRef::Edge(e)) => edge::faces(&b, e, None).unwrap(),
                                    Some(EntityRef::Vertex(v)) => vertex::faces(&b, v).unwrap(),
                                    other => panic!("{hit:?} from {o:?} along {d:?}: {other:?}"),
                                };
                            assert!(
                                faces.contains(&hit.face),
                                "{hit:?} from {o:?} along {d:?}: {faces:?}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
            assert!(checked > 300, "{checked}");
        }
    }

    /// [`face_hits_kept`] answers every ray as [`face_hits`] does, while the rays make the
    /// B-rep's missing UV trim curves (every one taken off first), and its kept queries are not
    /// read for another B-rep: a scan over a cylinder, then over a box with a sphere on top
    /// (two lumps), with one [`KeptRays`] for both, hit for hit (distance, point, face) as
    /// fresh rays on copies of each; between them a narrower cylinder whose faces have the
    /// cylinder's ids, so only the body's identity tells its queries from the cylinder's. Rays
    /// along and across the axes, through edges, seams and poles and past the bodies.
    #[test]
    fn rays_kept_on_one_brep_hit_as_fresh_rays_do() {
        let mut k = Kernel::default();
        let strip = |b: &mut Brep| {
            let uses: Vec<_> = b.edgeuses().ids().collect();
            for u in uses {
                b.edgeuse_mut(u).unwrap().uv_trim_curve = None;
            }
        };
        let cylinder = |k: &mut Kernel| {
            crate::primitive::api_primitives::create_cylinder(k, Point3::ZERO, 5.0, 20.0).unwrap()
        };
        // the same faces by id as `cylinder`'s, another body
        let narrower = |k: &mut Kernel| {
            crate::primitive::api_primitives::create_cylinder(k, Point3::ZERO, 3.0, 20.0).unwrap()
        };
        let two = |k: &mut Kernel| {
            let block = crate::primitive::api_primitives::create_box(
                k,
                Point3::new(-5.0, -5.0, 0.0),
                10.0,
                10.0,
                10.0,
            )
            .unwrap();
            let ball = crate::primitive::api_primitives::create_sphere(
                k,
                Point3::new(0.0, 0.0, 20.0),
                2.0,
            )
            .unwrap();
            crate::boolean::api_brep::boolean_union(k, block, ball).unwrap()
        };
        let mut rays = Vec::new();
        for i in -6..=6 {
            for j in -6..=6 {
                let (a, c) = (f64::from(i), f64::from(j));
                rays.push((Point3::new(-30.0, a, 10.0 + c), Vec3::new(1.0, 0.0, 0.0)));
                rays.push((Point3::new(a, c, -30.0), Vec3::new(0.0, 0.0, 1.0)));
                rays.push((
                    Point3::new(a, -30.0, 20.0 + 0.5 * c),
                    Vec3::new(0.0, 1.0, 0.0),
                ));
                rays.push((Point3::new(a, c, 10.0), Vec3::new(1.0, 1.0, 0.5)));
            }
        }
        let hits = |h: Vec<FaceHit>| {
            h.into_iter()
                .map(|h| (h.distance, h.point, h.face))
                .collect::<Vec<_>>()
        };
        let mut kept = KeptRays::default();
        for make in [&cylinder as &dyn Fn(&mut Kernel) -> Brep, &narrower, &two] {
            let (mut scanned, mut fresh) = (make(&mut k), make(&mut k));
            strip(&mut scanned);
            strip(&mut fresh);
            for &(o, d) in &rays {
                let ray = Ray::new(o, d).unwrap();
                let want = hits(face_hits(&k, &mut fresh, ray).unwrap());
                let got = hits(face_hits_kept(&k, &mut scanned, ray, &mut kept).unwrap());
                assert_eq!(got, want, "ray from {o:?} along {d:?}");
            }
            assert!(kept.query.is_some());
            assert!(
                scanned
                    .edgeuses()
                    .iter()
                    .any(|(_, u)| u.uv_trim_curve.is_some()),
                "the rays made no UV trim curves: the case does not test them"
            );
        }
    }

    /// The rays of the #21325 review. Along +x at y = 0, z = 10 the radius-5 cylinder about z
    /// is crossed at x = -5 and on its seam at x = 5: two hits, at 15 and 25, and the same
    /// two from x = 20 the other way. Up the axis of the radius-2 sphere at (0, 0, 20) from
    /// the origin: its poles once each, at 18 and 22; along +x at z = 20, (2, 0, 20) on its
    /// seam once. Past the side y = 5 of the cube [-5, 5]^3 by 5e-4, outside the zone
    /// tolerance, nothing, as for `first_face_hit`. From (1, 1, 1) through the corner
    /// (5, 5, 5) the three faces there at that point and one distance, 4 sqrt 3, in the faces'
    /// order; from (1, 1, 0) through the edge x = y = 5 its two faces at (5, 5, 0), 4 sqrt 2.
    #[test]
    fn a_ray_through_a_seam_pole_edge_or_corner_hits_each_face_there_once() {
        let mut k = Kernel::default();
        let along = |k: &Kernel, b: &mut Brep, o: [f64; 3], d: [f64; 3]| {
            let ray = Ray::new(Point3::new(o[0], o[1], o[2]), Vec3::new(d[0], d[1], d[2]));
            face_hits(k, b, ray.unwrap()).unwrap()
        };
        let at = |hits: &[FaceHit], want: &[(f64, [f64; 3])]| {
            assert_eq!(hits.len(), want.len(), "{hits:?}");
            for (hit, (distance, [x, y, z])) in hits.iter().zip(want) {
                assert!((hit.distance - distance).abs() < 1e-9, "{hits:?}");
                assert!(
                    hit.point.distance(Point3::new(*x, *y, *z)) < 1e-9,
                    "{hits:?}"
                );
            }
        };
        let mut tube =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let hits = along(&k, &mut tube, [-20.0, 0.0, 10.0], [1.0, 0.0, 0.0]);
        at(
            &hits,
            &[(15.0, [-5.0, 0.0, 10.0]), (25.0, [5.0, 0.0, 10.0])],
        );
        let hits = along(&k, &mut tube, [20.0, 0.0, 10.0], [-1.0, 0.0, 0.0]);
        at(
            &hits,
            &[(15.0, [5.0, 0.0, 10.0]), (25.0, [-5.0, 0.0, 10.0])],
        );

        let mut ball = crate::primitive::api_primitives::create_sphere(
            &mut k,
            Point3::new(0.0, 0.0, 20.0),
            2.0,
        )
        .unwrap();
        let hits = along(&k, &mut ball, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        at(&hits, &[(18.0, [0.0, 0.0, 18.0]), (22.0, [0.0, 0.0, 22.0])]);
        let hits = along(&k, &mut ball, [-20.0, 0.0, 20.0], [1.0, 0.0, 0.0]);
        at(
            &hits,
            &[(18.0, [-2.0, 0.0, 20.0]), (22.0, [2.0, 0.0, 20.0])],
        );

        let mut cube = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, -5.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let past = [-20.0, 5.0005, 0.0];
        assert!(along(&k, &mut cube, past, [1.0, 0.0, 0.0]).is_empty());
        let first = |b: &mut Brep, o: [f64; 3], d: [f64; 3]| {
            let ray = Ray::new(Point3::new(o[0], o[1], o[2]), Vec3::new(d[0], d[1], d[2]));
            BrepQuery::of_brep(b)
                .first_face_hit(&k, b, ray.unwrap())
                .unwrap()
        };
        assert_eq!(first(&mut cube, past, [1.0, 0.0, 0.0]), None);
        let order = bp1::faces(&cube, None).unwrap();
        let rank = |f: FaceId| order.iter().position(|&g| g == f).unwrap();
        for (o, d, faces, distance, [x, y, z]) in [
            (
                [1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                3,
                4.0 * 3.0_f64.sqrt(),
                [5.0, 5.0, 5.0],
            ),
            (
                [1.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                2,
                4.0 * 2.0_f64.sqrt(),
                [5.0, 5.0, 0.0],
            ),
        ] {
            let hits = along(&k, &mut cube, o, d);
            assert_eq!(hits.len(), faces, "{hits:?}");
            assert!((hits[0].distance - distance).abs() < 1e-9, "{hits:?}");
            assert!(
                hits[0].point.distance(Point3::new(x, y, z)) < 1e-9,
                "{hits:?}"
            );
            for pair in hits.windows(2) {
                assert_eq!(pair[0].point, pair[1].point, "{hits:?}");
                assert_eq!(pair[0].distance, pair[1].distance, "{hits:?}");
                assert!(rank(pair[0].face) < rank(pair[1].face), "{hits:?}");
            }
            let one = first(&mut cube, o, d).unwrap();
            assert!(hits.iter().any(|h| h.face == one.face), "{one:?} {hits:?}");
        }
    }

    /// The rays of the #21603 review. Along +x at z = 10, y = 4.9999 the radius-5 cylinder
    /// about z is crossed at a grazing angle at x = -+sqrt(25 - 4.9999^2), about 0.0316: two
    /// hits, the first where `first_face_hit` lands; the same for the radius-2 sphere at
    /// (0, 0, 20) along +x at y = 1.999, z = 20. Through the axis of the radius-4e-4 cylinder
    /// from 20 away, its two crossings 8e-4 apart are two hits, at 19.9996 and 20.0004, the
    /// first where `first_face_hit` lands. At y = 4.99999 the ray is within the tolerance of
    /// the cylinder's side over a stretch: its two ends, 20 -+ sqrt(25 - y^2), are the hits.
    /// Through the hole of the torus of radii 10 and 2 about z, along +x at y = 7.99999, the
    /// outer crossings at 20 -+ sqrt(144 - y^2) and the ends of the stretch past the hole at
    /// 20 -+ sqrt(64 - y^2): four hits of its one face. Along +x in the plane z = 5 of the cube
    /// [-5, 5]^3, the ray lies along that face: only the sides x = -5 and x = 5, at 15 and 25.
    #[test]
    fn a_grazing_or_close_pair_of_crossings_are_hits_and_a_stretch_along_a_face_is_none() {
        let mut k = Kernel::default();
        let ray = |o: [f64; 3]| Ray::new(Point3::new(o[0], o[1], o[2]), Vec3::new(1.0, 0.0, 0.0));
        let both = |k: &Kernel, b: &mut Brep, o: [f64; 3]| {
            let hits = face_hits(k, b, ray(o).unwrap()).unwrap();
            let first = BrepQuery::of_brep(b)
                .first_face_hit(k, b, ray(o).unwrap())
                .unwrap()
                .unwrap();
            (hits, first)
        };
        let mut tube =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let mut ball = crate::primitive::api_primitives::create_sphere(
            &mut k,
            Point3::new(0.0, 0.0, 20.0),
            2.0,
        )
        .unwrap();
        let mut thin = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(1.0, 0.0, 0.0),
            4e-4,
            1.0,
        )
        .unwrap();
        for (b, o, half) in [
            (
                &mut tube,
                [-20.0, 4.9999, 10.0],
                (25.0 - 4.9999_f64 * 4.9999).sqrt(),
            ),
            (
                &mut ball,
                [-20.0, 1.999, 20.0],
                (4.0 - 1.999_f64 * 1.999).sqrt(),
            ),
            (&mut thin, [-19.0, 0.0, 0.5], 4e-4),
        ] {
            let (hits, first) = both(&k, b, o);
            assert_eq!(hits.len(), 2, "{hits:?}");
            assert!((hits[0].distance - (20.0 - half)).abs() < 1e-6, "{hits:?}");
            assert!((hits[1].distance - (20.0 + half)).abs() < 1e-6, "{hits:?}");
            assert!(
                (first.distance - hits[0].distance).abs() < 1e-6,
                "{first:?} {hits:?}"
            );
        }
        let close = |hits: &[FaceHit], want: &[f64]| {
            assert_eq!(hits.len(), want.len(), "{hits:?}");
            for (hit, distance) in hits.iter().zip(want) {
                assert!((hit.distance - distance).abs() < 1e-6, "{hits:?}");
            }
        };
        let (hits, first) = both(&k, &mut tube, [-20.0, 4.99999, 10.0]);
        let half = (25.0 - 4.99999_f64 * 4.99999).sqrt();
        close(&hits, &[20.0 - half, 20.0 + half]);
        assert!(
            (first.distance - hits[0].distance).abs() < 1e-6,
            "{first:?} {hits:?}"
        );
        let mut ring =
            crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 10.0, 2.0)
                .unwrap();
        let (hits, first) = both(&k, &mut ring, [-20.0, 7.99999, 0.0]);
        let outer = (144.0 - 7.99999_f64 * 7.99999).sqrt();
        let inner = (64.0 - 7.99999_f64 * 7.99999).sqrt();
        close(
            &hits,
            &[20.0 - outer, 20.0 - inner, 20.0 + inner, 20.0 + outer],
        );
        assert!(
            (first.distance - hits[0].distance).abs() < 1e-6,
            "{first:?} {hits:?}"
        );

        let mut cube = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, -5.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let hits = face_hits(&k, &mut cube, ray([-20.0, 0.0, 5.0]).unwrap()).unwrap();
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!((hits[0].distance - 15.0).abs() < 1e-9, "{hits:?}");
        assert!((hits[1].distance - 25.0).abs() < 1e-9, "{hits:?}");
        assert_ne!(hits[0].face, hits[1].face, "{hits:?}");
    }

    /// The rays of the third #21603 review. Along +z at x = 1.99999, y = 0, the ray grazes
    /// the radius-2 sphere's equator in its seam's half-plane: the ends of its stretch, on the
    /// seam, are its crossings 20 -+ sqrt(4 - x^2). Along +x at y = 4.99999, z = 19.999995 it
    /// grazes the rim of the radius-5 cylinder of height 20: the ends of the side's stretch
    /// are its crossings 20 -+ sqrt(25 - y^2). At a slope e of 1e-3 and 1e-4, up the cylinder
    /// from (0, 5 - 30e, -20) along (0, e, 1), it enters the bottom at 20 sqrt(1 + e^2) and
    /// crosses the side at a shallow angle at 30 sqrt(1 + e^2); from (0, 5 + 5e, 5) along
    /// (0, -e, 1) it enters the side at 5 sqrt(1 + e^2) and leaves the top at
    /// 15 sqrt(1 + e^2), its side crossing on a span join of the side's surface (#21621). The
    /// first hit of each where `first_face_hit` lands, and on the shallow rays at the same face.
    #[test]
    fn a_ray_grazing_a_seam_or_a_rim_or_crossing_a_wall_shallowly_meets_it() {
        let mut k = Kernel::default();
        let hits_and_first = |k: &Kernel, b: &mut Brep, o: [f64; 3], d: [f64; 3]| {
            let ray = || Ray::new(Point3::new(o[0], o[1], o[2]), Vec3::new(d[0], d[1], d[2]));
            let hits = face_hits(k, b, ray().unwrap()).unwrap();
            let first = BrepQuery::of_brep(b)
                .first_face_hit(k, b, ray().unwrap())
                .unwrap()
                .unwrap();
            (hits, first)
        };
        let close = |hits: &[FaceHit], want: &[f64]| {
            assert_eq!(hits.len(), want.len(), "{hits:?}");
            for (hit, distance) in hits.iter().zip(want) {
                assert!((hit.distance - distance).abs() < 1e-6, "{hits:?}");
            }
        };
        let mut ball =
            crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 2.0).unwrap();
        let (hits, first) = hits_and_first(&k, &mut ball, [1.99999, 0.0, -20.0], [0.0, 0.0, 1.0]);
        let half = (4.0 - 1.99999_f64 * 1.99999).sqrt();
        close(&hits, &[20.0 - half, 20.0 + half]);
        assert!(
            (first.distance - hits[0].distance).abs() < 1e-6,
            "{first:?} {hits:?}"
        );

        let mut tube =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let (hits, first) =
            hits_and_first(&k, &mut tube, [-20.0, 4.99999, 19.999995], [1.0, 0.0, 0.0]);
        let half = (25.0 - 4.99999_f64 * 4.99999).sqrt();
        close(&hits, &[20.0 - half, 20.0 + half]);
        assert!(
            (first.distance - hits[0].distance).abs() < 1e-6,
            "{first:?} {hits:?}"
        );

        for e in [1e-3, 1e-4] {
            let stretch = (1.0_f64 + e * e).sqrt();
            let (hits, first) =
                hits_and_first(&k, &mut tube, [0.0, 5.0 - 30.0 * e, -20.0], [0.0, e, 1.0]);
            close(&hits, &[20.0 * stretch, 30.0 * stretch]);
            assert!(
                (first.distance - hits[0].distance).abs() < 1e-6 && first.face == hits[0].face,
                "{e} {first:?} {hits:?}"
            );
            let (hits, first) =
                hits_and_first(&k, &mut tube, [0.0, 5.0 + 5.0 * e, 5.0], [0.0, -e, 1.0]);
            close(&hits, &[5.0 * stretch, 15.0 * stretch]);
            assert!(
                (first.distance - hits[0].distance).abs() < 1e-6 && first.face == hits[0].face,
                "{e} {first:?} {hits:?}"
            );
        }
    }

    /// At each latitude and longitude, the ray passes the centre at distance `offset`
    /// and at ray parameter 20. Its squared distance to the centre is therefore
    /// `offset² + (t - 20)²`, including when the ray lies in the seam plane.
    fn check_sphere_silhouette_hits(inset: f64, expected: &[f64]) {
        let mut k = Kernel::default();
        for latitude in [0.0_f64, 45.0] {
            let (sin_lat, cos_lat) = det::sin_cos(latitude.to_radians());
            for longitude in [0.0_f64, 30.0, 90.0, 200.0] {
                let mut ball =
                    crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 2.0)
                        .unwrap();
                let (sin_lon, cos_lon) = det::sin_cos(longitude.to_radians());
                let radial = Vec3::new(cos_lon, sin_lon, 0.0);
                let axis = Vec3::new(0.0, 0.0, 1.0);
                let foot = (cos_lat * radial + sin_lat * axis) * (2.0 - inset);
                let direction = -sin_lat * radial + cos_lat * axis;
                let ray = Ray::new(foot - 20.0 * direction, direction).unwrap();
                let hits = face_hits(&k, &mut ball, ray).unwrap();
                let case = (inset, latitude, longitude);
                assert_eq!(hits.len(), expected.len(), "{case:?}: {hits:?}");
                for (hit, distance) in hits.iter().zip(expected) {
                    assert!((hit.distance - distance).abs() < 1e-9, "{case:?}: {hits:?}");
                }
            }
        }
    }

    #[test]
    fn a_ray_just_inside_a_sphere_silhouette_crosses_twice_on_and_off_the_seam() {
        for inset in [1e-7, 1e-6] {
            let half = (inset * (4.0_f64 - inset)).sqrt();
            check_sphere_silhouette_hits(inset, &[20.0 - half, 20.0 + half]);
        }
    }

    #[test]
    fn a_tangent_ray_touches_a_sphere_once_on_and_off_the_seam() {
        check_sphere_silhouette_hits(0.0, &[20.0]);
    }

    #[test]
    fn a_sphere_ray_keeps_a_graze_or_origin_contact_within_the_zone_tolerance() {
        let mut k = Kernel::default();
        let cases: [(Point3, Vec3, &[f64]); 3] = [
            // The ray points away from the sphere. Its closest point is its real start.
            (Point3::new(2.000_005, 0.0, 0.0), Vec3::X, &[0.0]),
            // The minimum gap is at the equator, inside and outside the zone tolerance.
            (Point3::new(2.000_005, 0.0, -20.0), Vec3::Z, &[20.0]),
            (Point3::new(2.000_02, 0.0, -20.0), Vec3::Z, &[]),
        ];
        for (origin, direction, expected) in cases {
            let mut ball =
                crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 2.0).unwrap();
            let hits = face_hits(&k, &mut ball, Ray::new(origin, direction).unwrap()).unwrap();
            assert_eq!(hits.len(), expected.len(), "{origin:?}: {hits:?}");
            for (hit, distance) in hits.iter().zip(expected) {
                assert!(
                    (hit.distance - distance).abs() < 1e-9,
                    "{origin:?}: {hits:?}"
                );
            }
        }
    }

    /// #21621 and the #22030 reviews: shallow rays through a cylinder's side. On the
    /// cylinder of radius r and height 4r about z, the ray through p = r(cos t, sin t, 0) +
    /// (0, 0, 2r) on its side along d = c r̂ + s t̂ + ẑ (r̂ and t̂ the radial and tangent
    /// directions at p; c = -e inward, e outward), from p - rd. At p + kd its
    /// squared distance from the axis is r^2 + 2rck + (c^2 + s^2)k^2, so it crosses the side
    /// at k = 0 and at k = -2rc / (c^2 + s^2). A hit is a point of the side within T (the
    /// zone tolerance plus the side's) of the ray, so its k is where that distance is within
    /// T of r: between the roots for r + T and not between those for r - T; both queries
    /// give the side first, at a k in that set's piece around the first crossing past the
    /// origin (k = -r), and `first_face_hit`'s point is the surface's at its (u, v), within
    /// T of the ray. The origin is outside the side for every inward ray, and inside it
    /// for an outward one only where c^2 + s^2 < 2c (the unskewed ones among them).
    /// Unskewed and inward, the ray then leaves through the top at k = 2r, within T. The
    /// rays, each inward and outward unless said: on radius 5, e = 1e-4, 1e-3 and 2e-3,
    /// s = 0, +-0.003, +-0.01, +-0.05, at t = 0 (the seam), 45, 89, 90, 180 and 270 degrees
    /// (90, 180 and 270 the joins of the side surface's spans), the unskewed one at 270
    /// degrees at e = 1e-4 outward only; on radius 500, 5000 and 50000, e = 1e-5,
    /// s = 0.01, at 67.5 degrees, inward only; on radius 50000, e = 1e-3 and 1e-4,
    /// s = +-0.1, at 67.5, 80, 85 and 90; on radius 0.5, e = 1e-4, s = +-0.01, at 89 and
    /// 90. `first_face_hit`'s distance is its point's from the origin, within T. Every ray
    /// that misses is listed.
    #[test]
    fn a_shallow_ray_meets_a_cylinder_side_at_its_seam_and_span_joins() {
        let mut k = Kernel::default();
        // the roots of a k^2 + b k = rhs, least first (b is never 0 here)
        let roots = |a: f64, b: f64, rhs: f64| -> Option<(f64, f64)> {
            let disc = b * b + 4.0 * a * rhs;
            if disc < 0.0 {
                return None;
            }
            let q = -0.5 * (b + b.signum() * disc.sqrt());
            let (k1, k2) = (q / a, -rhs / q);
            Some((k1.min(k2), k1.max(k2)))
        };
        // each ray's directions: `true` is inward (c = -e)
        let (both, inward_only, outward_only): (&[bool], &[bool], &[bool]) =
            (&[true, false], &[true], &[false]);
        let mut cases = Vec::new();
        for e in [1e-4, 1e-3, 2e-3] {
            for degrees in [0.0_f64, 45.0, 89.0, 90.0, 180.0, 270.0] {
                for skew in [0.0, 0.003, -0.003, 0.01, -0.01, 0.05, -0.05] {
                    let unskewed_at_270 = e == 1e-4 && degrees == 270.0 && skew == 0.0;
                    let inwards = if unskewed_at_270 { outward_only } else { both };
                    cases.push((5.0, e, skew, degrees, inwards));
                }
            }
        }
        for r in [500.0, 5000.0, 50000.0] {
            cases.push((r, 1e-5, 0.01, 67.5, inward_only));
        }
        for e in [1e-3, 1e-4] {
            for degrees in [67.5, 80.0, 85.0, 90.0] {
                for skew in [0.1, -0.1] {
                    cases.push((50000.0, e, skew, degrees, both));
                }
            }
        }
        for degrees in [89.0, 90.0] {
            for skew in [0.01, -0.01] {
                cases.push((0.5, 1e-4, skew, degrees, both));
            }
        }
        let mut bodies: Vec<(f64, Brep, FaceId, FaceId, f64)> = Vec::new();
        let mut misses = Vec::new();
        for (r, e, skew, degrees, inwards) in cases {
            if !bodies.iter().any(|body| body.0 == r) {
                let mut tube = crate::primitive::api_primitives::create_cylinder(
                    &mut k,
                    Point3::ZERO,
                    r,
                    4.0 * r,
                )
                .unwrap();
                let middle = Point3::new(0.0, 0.0, 2.0 * r);
                let mut face_along = |d: Vec3| {
                    let ray = Ray::new(middle, d).unwrap();
                    BrepQuery::of_brep(&tube)
                        .first_face_hit(&k, &mut tube, ray)
                        .unwrap()
                        .unwrap()
                        .face
                };
                let side = face_along(Vec3::new(1.0, 1.0, 0.0));
                let top = face_along(Vec3::new(0.0, 0.0, 1.0));
                let within = brep_zone_tol_3d(&k, &tube, SmallTopoType::NormalSize)
                    + face::p2::tolerance(&tube, side).unwrap();
                bodies.push((r, tube, side, top, within));
            }
            let Some((_, tube, side, top, within)) = bodies.iter_mut().find(|body| body.0 == r)
            else {
                continue;
            };
            let (side, top, within) = (*side, *top, *within);
            let (sin, cos) = det::sin_cos(degrees.to_radians());
            let radial = Vec3::new(cos, sin, 0.0);
            let tangent = Vec3::new(-sin, cos, 0.0);
            let p = Point3::new(r * cos, r * sin, 2.0 * r);
            for &inward in inwards {
                let c = if inward { -e } else { e };
                let d = radial * c + tangent * skew + Vec3::new(0.0, 0.0, 1.0);
                let length = d.length();
                let ray = Ray::new(p - d * r, d).unwrap();
                let at = (r, e, skew, degrees, inward);
                let (a, b) = (c * c + skew * skew, 2.0 * r * c);
                let first = [0.0, -b / a]
                    .into_iter()
                    .filter(|&k1| k1 > -r)
                    .fold(f64::INFINITY, f64::min);
                let (p1, p2) = roots(a, b, det::powi(r + within, 2) - r * r).unwrap();
                let (lo, hi) = match roots(a, b, det::powi(r - within, 2) - r * r) {
                    Some((q1, _)) if first <= q1 => (p1, q1),
                    Some((_, q2)) if first >= q2 => (q2, p2),
                    Some(_) => (first, first),
                    None => (p1, p2),
                };
                let slack = 1e-9 * (1.0 + r);
                let in_band = |distance: f64| {
                    let k1 = distance / length - r;
                    k1 >= lo - slack && k1 <= hi + slack
                };
                let hits = face_hits(&k, tube, ray).unwrap();
                if !hits
                    .first()
                    .is_some_and(|h| h.face == side && in_band(h.distance))
                {
                    misses.push(format!("face_hits {at:?}: {hits:?}, k in [{lo}, {hi}]"));
                }
                if skew == 0.0 && inward {
                    let top_at = 3.0 * r * length;
                    let leaves = hits.get(1).is_some_and(|h| {
                        h.face == top && (h.distance - top_at).abs() <= within * length
                    });
                    if hits.len() != 2 || !leaves {
                        misses.push(format!("face_hits top {at:?}: {hits:?}"));
                    }
                }
                let found = BrepQuery::of_brep(tube)
                    .first_face_hit(&k, tube, ray)
                    .unwrap();
                let Some(first_hit) = found else {
                    misses.push(format!("first_face_hit {at:?}: none, k in [{lo}, {hi}]"));
                    continue;
                };
                let surface = face::p2::surface(tube, side).unwrap().unwrap();
                let w = first_hit.point - ray.origin;
                let off_ray = (w - ray.direction * w.dot(ray.direction)).length();
                if first_hit.face != side
                    || !in_band(first_hit.distance)
                    || surface.evaluate_point(&k, first_hit.uv).unwrap() != first_hit.point
                    || off_ray > within
                    || (w.length() - first_hit.distance).abs() > within
                {
                    misses.push(format!(
                        "first_face_hit {at:?}: {first_hit:?}, k in [{lo}, {hi}]"
                    ));
                }
            }
        }
        assert!(
            misses.is_empty(),
            "{} misses:\n{}",
            misses.len(),
            misses.join("\n")
        );
    }

    /// Rays through the middle of each edge and each corner of the box [0, 10]^3, from
    /// three directions each, and the #22030 review's rays: through the box's edges and
    /// corners, and from (5 + 5 cos 45, 5 sin 45, 25) and (10, 0, 25) along (-5, 0, -5)
    /// through the top rim of the radius-5 cylinder of height 20, the second on its seam.
    /// `first_face_hit` names the face `face_hits` gives first, at its distance within
    /// twice the zone tolerance, with its point the surface's at its (u, v).
    #[test]
    fn first_face_hit_at_an_edge_or_corner_is_face_hits_first() {
        let mut k = Kernel::default();
        let mut block =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let mut tube =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let half = 0.5_f64.sqrt();
        let mut rays = vec![
            ([20.0, 12.0, 5.0], [-10.0, -2.0, 0.0], false),
            ([20.0, 15.0, 5.0], [-10.0, -5.0, 0.0], false),
            ([15.0, 20.0, 5.0], [-5.0, -10.0, 0.0], false),
            ([20.0, 15.0, 17.0], [-10.0, -5.0, -7.0], false),
            ([20.0, 20.0, 20.0], [-1.0, -1.0, -1.0], false),
            ([-5.0, 5.0, 15.0], [5.0, 0.0, -5.0], false),
            (
                [5.0 + 5.0 * half, 5.0 * half, 25.0],
                [-5.0, 0.0, -5.0],
                true,
            ),
            ([10.0, 0.0, 25.0], [-5.0, 0.0, -5.0], true),
        ];
        let out = |c: f64| {
            if c == 0.0 {
                -1.0
            } else if c == 10.0 {
                1.0
            } else {
                0.0
            }
        };
        for x in [0.0, 5.0, 10.0] {
            for y in [0.0, 5.0, 10.0] {
                for z in [0.0, 5.0, 10.0] {
                    let n = [out(x), out(y), out(z)];
                    if n.iter().filter(|&&c| c != 0.0).count() < 2 {
                        continue;
                    }
                    for w in [[1.0, 1.0, 1.0], [1.0, 0.5, 0.25], [0.25, 1.0, 0.5]] {
                        let o = [
                            x + 10.0 * n[0] * w[0],
                            y + 10.0 * n[1] * w[1],
                            z + 10.0 * n[2] * w[2],
                        ];
                        rays.push((o, [x - o[0], y - o[1], z - o[2]], false));
                    }
                }
            }
        }
        let mut misses = Vec::new();
        for (o, d, on_tube) in rays {
            let b = if on_tube { &mut tube } else { &mut block };
            let within = 2.0 * brep_zone_tol_3d(&k, b, SmallTopoType::NormalSize);
            let ray = Ray::new(Point3::new(o[0], o[1], o[2]), Vec3::new(d[0], d[1], d[2])).unwrap();
            let hits = face_hits(&k, b, ray).unwrap();
            let first = BrepQuery::of_brep(b).first_face_hit(&k, b, ray).unwrap();
            let Some(first) = first else {
                misses.push(format!("{o:?} {d:?}: no first hit, {hits:?}"));
                continue;
            };
            let surface = face::p2::surface(b, first.face).unwrap().unwrap();
            let same = hits.first().is_some_and(|h| {
                h.face == first.face && (h.distance - first.distance).abs() <= within
            });
            if !same || surface.evaluate_point(&k, first.uv).unwrap() != first.point {
                misses.push(format!("{o:?} {d:?}: {first:?}, {hits:?}"));
            }
        }
        assert!(
            misses.is_empty(),
            "{} misses:\n{}",
            misses.len(),
            misses.join("\n")
        );
    }

    /// Shallow chords of a cylinder's side. On the cylinder of radius r and height 4r about
    /// z, the ray through p = r(cos θ, sin θ, 0) + (0, 0, 2r) on its side along
    /// d = c r̂ + s t̂ + ẑ (r̂ and t̂ the radial and tangent directions at p; c = −e inward,
    /// +e outward), from p − r d. At p + k d its squared distance from the axis is
    /// r² + 2rck + (c² + s²)k², so it crosses the side at k = 0 and at k = −2rc / (c² + s²),
    /// and halfway between them it is r c² / (2(c² + s²)) inside the side (2.5e-4 at r = 500,
    /// up to 2.5e-2 at r = 50000, against T = 2e-5: two transversal crossings, no touch).
    /// A hit is a point of the side within T (the zone tolerance plus the side's) of the ray,
    /// so its k is where that distance is within T of r: between the roots for r + T and
    /// not between those for r − T. Both queries give the side first, at a k in that set's
    /// piece around the first crossing past the origin (k = −r), and `first_face_hit`'s point
    /// is the surface's at its (u, v), within T of the ray. The rays: on r = 500, 5000 and
    /// 50000, e = 1e-5, s = ±0.01, θ = 67.5°, 80° and 85°.
    #[test]
    fn a_shallow_chord_of_a_cylinder_side_meets_it_first_at_its_first_crossing() {
        let mut k = Kernel::default();
        // the roots of a k² + b k = rhs, least first (b is never 0 here)
        let roots = |a: f64, b: f64, rhs: f64| -> Option<(f64, f64)> {
            let disc = b * b + 4.0 * a * rhs;
            if disc < 0.0 {
                return None;
            }
            let q = -0.5 * (b + b.signum() * disc.sqrt());
            let (k1, k2) = (q / a, -rhs / q);
            Some((k1.min(k2), k1.max(k2)))
        };
        let mut cases = Vec::new();
        for r in [500.0, 5000.0, 50000.0] {
            for degrees in [67.5_f64, 80.0, 85.0] {
                for skew in [0.01, -0.01] {
                    cases.push((r, 1e-5, skew, degrees));
                }
            }
        }
        let mut bodies: Vec<(f64, Brep, FaceId, f64)> = Vec::new();
        let mut misses = Vec::new();
        for (r, e, skew, degrees) in cases {
            if !bodies.iter().any(|body| body.0 == r) {
                let mut tube = crate::primitive::api_primitives::create_cylinder(
                    &mut k,
                    Point3::ZERO,
                    r,
                    4.0 * r,
                )
                .unwrap();
                let middle = Point3::new(0.0, 0.0, 2.0 * r);
                let mut face_along = |d: Vec3| {
                    let ray = Ray::new(middle, d).unwrap();
                    BrepQuery::of_brep(&tube)
                        .first_face_hit(&k, &mut tube, ray)
                        .unwrap()
                        .unwrap()
                        .face
                };
                let side = face_along(Vec3::new(1.0, 1.0, 0.0));
                let within = brep_zone_tol_3d(&k, &tube, SmallTopoType::NormalSize)
                    + face::p2::tolerance(&tube, side).unwrap();
                bodies.push((r, tube, side, within));
            }
            let (_, tube, side, within) = bodies.iter_mut().find(|body| body.0 == r).unwrap();
            let (side, within) = (*side, *within);
            let (sin, cos) = det::sin_cos(degrees.to_radians());
            let radial = Vec3::new(cos, sin, 0.0);
            let tangent = Vec3::new(-sin, cos, 0.0);
            let p = Point3::new(r * cos, r * sin, 2.0 * r);
            for inward in [true, false] {
                let c = if inward { -e } else { e };
                let d = radial * c + tangent * skew + Vec3::new(0.0, 0.0, 1.0);
                let length = d.length();
                let ray = Ray::new(p - d * r, d).unwrap();
                let at = (r, e, skew, degrees, inward);
                let (a, b) = (c * c + skew * skew, 2.0 * r * c);
                let first = [0.0, -b / a]
                    .into_iter()
                    .filter(|&k1| k1 > -r)
                    .fold(f64::INFINITY, f64::min);
                let (p1, p2) = roots(a, b, det::powi(r + within, 2) - r * r).unwrap();
                let (lo, hi) = match roots(a, b, det::powi(r - within, 2) - r * r) {
                    Some((q1, _)) if first <= q1 => (p1, q1),
                    Some((_, q2)) if first >= q2 => (q2, p2),
                    Some(_) => (first, first),
                    None => (p1, p2),
                };
                let slack = 1e-9 * (1.0 + r);
                let in_band = |distance: f64| {
                    let k1 = distance / length - r;
                    k1 >= lo - slack && k1 <= hi + slack
                };
                let hits = face_hits(&k, tube, ray).unwrap();
                if !hits
                    .first()
                    .is_some_and(|h| h.face == side && in_band(h.distance))
                {
                    misses.push(format!("face_hits {at:?}: {hits:?}, k in [{lo}, {hi}]"));
                }
                let found = BrepQuery::of_brep(tube)
                    .first_face_hit(&k, tube, ray)
                    .unwrap();
                let Some(first_hit) = found else {
                    misses.push(format!("first_face_hit {at:?}: none, k in [{lo}, {hi}]"));
                    continue;
                };
                let surface = face::p2::surface(tube, side).unwrap().unwrap();
                let w = first_hit.point - ray.origin;
                let off_ray = (w - ray.direction * w.dot(ray.direction)).length();
                if first_hit.face != side
                    || !in_band(first_hit.distance)
                    || surface.evaluate_point(&k, first_hit.uv).unwrap() != first_hit.point
                    || off_ray > within
                {
                    misses.push(format!(
                        "first_face_hit {at:?}: {first_hit:?}, k in [{lo}, {hi}]"
                    ));
                }
            }
        }
        assert!(
            misses.is_empty(),
            "{} misses:\n{}",
            misses.len(),
            misses.join("\n")
        );
    }

    /// #21621: a corner of the body's box at no finite distance from the ray's origin is
    /// refused, not answered with no hits: an origin at -1e155 on x, whose squared distance
    /// from the 10 x 10 x 10 box at (-5, -5, 0) overflows, and a locked box with a NaN or an
    /// infinite corner. The same box and ray from x = -20 give the two hits at 15 and 25
    /// before the box is locked and after it is unlocked. A solved point at no finite
    /// distance along the ray is a defect; one behind the origin is at it.
    #[test]
    fn a_reach_or_a_hit_distance_that_is_not_finite_is_refused() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let refused = |r: Result<Vec<FaceHit>>| matches!(r, Err(SolidError::InvalidInput { .. }));
        let far_off = Ray::new(Point3::new(-1e155, 0.0, 5.0), x).unwrap();
        assert!(refused(face_hits(&k, &mut b, far_off)));
        let ray = Ray::new(Point3::new(-20.0, 0.0, 5.0), x).unwrap();
        let met_at_15_and_25 = |k: &Kernel, b: &mut Brep| {
            let met: Vec<f64> = face_hits(k, b, ray)
                .unwrap()
                .iter()
                .map(|h| h.distance)
                .collect();
            met.len() == 2 && (met[0] - 15.0).abs() < 1e-9 && (met[1] - 25.0).abs() < 1e-9
        };
        assert!(met_at_15_and_25(&k, &mut b));
        for corner in [f64::NAN, f64::INFINITY] {
            b.set_locked_bounding_box(Some(Extent3d::from_points(
                Point3::ZERO,
                Point3::new(corner, 1.0, 1.0),
            )));
            assert!(refused(face_hits(&k, &mut b, ray)), "{corner}");
        }
        unlock_bounding_box(&mut b);
        assert!(met_at_15_and_25(&k, &mut b));

        for along in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let error = hit_distance(along).unwrap_err();
            assert!(
                matches!(error.query_failure(), Some(QueryFailure::Defect { .. })),
                "{along}: {error:?}"
            );
        }
        assert_eq!(hit_distance(-1e-13), Ok(0.0));
        assert_eq!(hit_distance(3.0), Ok(3.0));
    }

    /// #21621: a face whose box the ray passes clear of is not solved. Along +x at z = 5
    /// past the 10 x 10 x 10 box at (-5, -5, 0): through its middle (y = 0) the ray is clear
    /// of the four faces beside it and meets the two it is not clear of; 0.005 outside the
    /// side y = 5 (y = 5.005, within the margin of ten times the solves' 0.001) it is clear
    /// of the far side and of the bottom and top only, and meets nothing; 0.02 outside it is
    /// clear of all six. With a tolerance of 0.5 on each of its faces (their edges keep
    /// theirs), the ray 0.3 outside that side is clear of the far side, the bottom and the
    /// top only: a planar face's box is grown by its tolerance. Along +x at z = 10 past the
    /// radius-5 cylinder about z from 0 to 20: at y = 3 the ray is clear of both caps and
    /// meets the side, twice; at y = 12, past the side's control net, it is clear of all
    /// three.
    #[test]
    fn a_ray_is_clear_of_the_faces_whose_boxes_it_passes() {
        let mut k = Kernel::default();
        // the faces the ray along +x from (-20, y, z) is not clear of, and the face of each hit
        let near_and_met = |k: &Kernel, b: &mut Brep, y: f64, z: f64| {
            let ray = Ray::new(Point3::new(-20.0, y, z), Vec3::new(1.0, 0.0, 0.0)).unwrap();
            let reach = brep_zone_tol_3d(k, b, SmallTopoType::NormalSize).max(CURVE_TOLERANCE);
            assert!((reach - 0.001).abs() < 1e-15, "{reach}");
            let near: Vec<FaceId> = bp1::faces(b, None)
                .unwrap()
                .into_iter()
                .filter(|&f| !ray_clear_of_face(k, b, f, ray, reach).unwrap())
                .collect();
            let met: Vec<FaceId> = face_hits(k, b, ray)
                .unwrap()
                .iter()
                .map(|h| h.face)
                .collect();
            assert!(met.iter().all(|f| near.contains(f)), "{near:?} {met:?}");
            (near.len(), met.len())
        };
        let mut block = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(-5.0, -5.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        assert_eq!(near_and_met(&k, &mut block, 0.0, 5.0), (2, 2));
        assert_eq!(near_and_met(&k, &mut block, 5.005, 5.0), (3, 0));
        assert_eq!(near_and_met(&k, &mut block, 5.02, 5.0), (0, 0));
        let faces = bp1::faces(&block, None).unwrap();
        for &f in &faces {
            face::p3::set_tolerance(&mut block, f, 0.5, true, false).unwrap();
        }
        let ray = Ray::new(Point3::new(-20.0, 5.3, 5.0), Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let near = faces
            .iter()
            .filter(|&&f| !ray_clear_of_face(&k, &block, f, ray, CURVE_TOLERANCE).unwrap())
            .count();
        assert_eq!(near, 3);
        let mut cylinder =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        assert_eq!(near_and_met(&k, &mut cylinder, 3.0, 10.0), (1, 2));
        assert_eq!(near_and_met(&k, &mut cylinder, 12.0, 10.0), (0, 0));
    }

    /// A blend held by its definition is passed clear of by its net's box too: the ball of
    /// radius 2 rolled along x over the planes y = 0 and z = 0 (a quarter cylinder about
    /// y = z = 2, its net within 0..2 of y and z). Along +y, the ray at z = 1 meets it once, at
    /// y = 2 - sqrt(3); 0.005 past its edge z = 2 the ray is near it and meets nothing; at
    /// z = 3 it is clear of it.
    #[test]
    fn a_ray_is_clear_of_a_blend_whose_net_it_passes() {
        let (mut k, blend) = crate::surface::extend::test_support::round_blend(1, true);
        assert!(blend.bound() < 1e-6, "{}", blend.bound());
        let (mut b, face) = blend_face(&mut k, blend);
        // whether the ray at `z` is clear of the face, and where it meets it
        let mut at = |z: f64| {
            let ray = Ray::new(Point3::new(5.0, -20.0, z), Vec3::new(0.0, 1.0, 0.0)).unwrap();
            let reach = brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize).max(CURVE_TOLERANCE);
            let clear = ray_clear_of_face(&k, &b, face, ray, reach).unwrap();
            (clear, face_hits(&k, &mut b, ray).unwrap())
        };
        let (clear, hits) = at(1.0);
        assert!(!clear);
        let [hit] = hits.as_slice() else {
            panic!("{hits:?}")
        };
        assert!((hit.point.y - (2.0 - 3f64.sqrt())).abs() < 1e-6, "{hit:?}");
        assert_eq!(at(2.005), (false, Vec::new()));
        assert_eq!(at(3.0), (true, Vec::new()));
    }

    /// The skip box of a blend holds its definition, the true surface, and not just its net:
    /// the blend above with its net moved 0.5 along x off the definition (a quarter cylinder
    /// about y = z = 2 from x = 0 to 10) and its bound grown by as much. Down -z at y = 1, the
    /// ray at x = 0.1 passes 0.4 clear of the net's box but meets the definition, 0.1 inside its
    /// edge x = 0: it is not ruled out. At x = -3 it is.
    #[test]
    fn a_ray_near_the_edge_of_a_blend_off_its_net_is_not_ruled_out() {
        use crate::geom::axis2_placement::Axis2Placement;
        let (mut k, mut blend) = crate::surface::extend::test_support::round_blend(1, true);
        let shift = Axis2Placement::new(Point3::new(0.5, 0.0, 0.0), Vec3::X, Vec3::Y);
        blend.net.transform(&shift, None).unwrap();
        blend.def.bound += 0.5;
        let (b, face) = blend_face(&mut k, blend);
        let reach = brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize).max(CURVE_TOLERANCE);
        // whether the ray at `x` is clear of the face
        let clear_at = |x: f64| {
            let ray = Ray::new(Point3::new(x, 1.0, 20.0), Vec3::new(0.0, 0.0, -1.0)).unwrap();
            ray_clear_of_face(&k, &b, face, ray, reach).unwrap()
        };
        assert!(!clear_at(0.1));
        assert!(clear_at(-3.0));
    }

    /// A B-rep of one face on `blend` over its net's whole domain.
    fn blend_face(
        k: &mut Kernel,
        blend: crate::surface::procedural_blend::ProceduralBlend,
    ) -> (Brep, FaceId) {
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        let domain = blend.net().natural_uv_domain();
        let unset = crate::geom::tol::USE_DEFAULT;
        let mut b = crate::topology::brep::p3::new_brep(k, unset, unset).unwrap();
        let face = {
            let mut state = bp2::ArenaNotifyState::new(&b);
            let mut env = state.env(None);
            let mut marks = crate::topology::topology_traverser::Marks::default();
            let this_face = |f| arena_identity(CacheObject::Face(f));
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            create_face_from_surface(k, &mut b, Some(blend.into()), &domain, &mut fenv).unwrap()
        };
        (b, face)
    }

    /// A segment along the axis of the radius-5 cylinder about z from 0 to 20 is clear of its
    /// side by 0.001 well inside it (at 3 from the axis) and just outside it (5.002), where the
    /// side's box does not rule it out, but not on the side (5) nor within 0.001 of it
    /// (4.9995); one across it at 3 from the axis, both its ends outside, is not clear, and one
    /// across at 6 is. Where it is clear the ray meets nothing on the side.
    #[test]
    fn a_segment_along_a_cylinders_axis_is_clear_of_its_side_off_the_wall() {
        let mut k = Kernel::default();
        let mut cylinder =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap();
        let side = bp1::faces(&cylinder, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    face::p2::surface(&cylinder, f).unwrap().map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let clear = |a: Point3, b: Point3| {
            segment_clear_of_cylinder(&cylinder, side, a, b, CURVE_TOLERANCE).unwrap()
        };
        let along = |r: f64| clear(Point3::new(r, 0.0, -10.0), Point3::new(r, 0.0, 30.0));
        assert_eq!(
            [3.0, 4.9995, 5.0, 5.002].map(along),
            [true, false, false, true]
        );
        let across = |y: f64| clear(Point3::new(-20.0, y, 10.0), Point3::new(20.0, y, 10.0));
        assert_eq!([3.0, 6.0].map(across), [false, true]);
        for r in [3.0, 5.002] {
            let ray = Ray::new(Point3::new(r, 0.0, -10.0), Vec3::new(0.0, 0.0, 1.0)).unwrap();
            let hits = face_hits(&k, &mut cylinder, ray).unwrap();
            assert!(hits.iter().all(|h| h.face != side), "{r}: {hits:?}");
        }
    }

    /// A ray's direction is made unit whatever its finite length: (1e200, 0, 0), whose squared
    /// length overflows, is the unit +x; one shorter than `EFF_ZERO`, such as (1e-200, 0, 0) or
    /// (1e-13, 0, 0), is refused, while (2e-12, 0, 0) is a ray along +x.
    #[test]
    fn a_ray_direction_is_unit_at_any_finite_length_and_refused_below_zero() {
        let unit = |d: Vec3| Ray::new(Point3::ZERO, d).map(|r| r.direction());
        let x = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(unit(Vec3::new(1e200, 0.0, 0.0)), Ok(x));
        assert_eq!(unit(Vec3::new(-1e300, 0.0, 0.0)), Ok(-x));
        let huge = unit(Vec3::new(1e308, 1e308, 0.0)).unwrap();
        let half = core::f64::consts::FRAC_1_SQRT_2;
        assert!(
            (huge - Vec3::new(half, half, 0.0)).length() < 1e-15,
            "{huge:?}"
        );
        assert!((unit(Vec3::new(2e-12, 0.0, 0.0)).unwrap() - x).length() < 1e-15);
        let refused = |d: Vec3| matches!(unit(d), Err(SolidError::InvalidInput { .. }));
        assert!(refused(Vec3::new(1e-200, 0.0, 0.0)));
        assert!(refused(Vec3::new(1e-13, 0.0, 0.0)));
    }

    /// A query keeps the face caches its ray solves build (upstream keeps them on the
    /// surfaces): a face's cache is built once however many points it classifies, and
    /// the classifications equal those of a fresh query per point (#2494).
    #[test]
    fn classifications_build_each_face_cache_once() {
        let mut k = Kernel::default();
        let mut cylinder = || {
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 20.0)
                .unwrap()
        };
        let (mut kept_brep, mut fresh_brep) = (cylinder(), cylinder());
        let points = [
            Point3::new(1.0, 1.0, 5.0),
            Point3::new(-2.0, 1.0, 15.0),
            Point3::new(0.5, -3.0, 10.0),
            Point3::new(10.0, 0.0, 10.0),
            Point3::new(0.0, 0.0, 30.0),
        ];
        let faces = kept_brep.faces().ids().count();

        let query = BrepQuery::of_brep(&kept_brep);
        let mut kept = Vec::new();
        for p in points {
            for boundary in [false, true] {
                let pc = query.point_3d_classify(&k, &mut kept_brep, p, 1e-6, boundary);
                kept.push(format!("{pc:?}"));
            }
        }
        let builds = query.face_caches.builds();
        assert!(builds > 0, "the ray fires reach a face cache");
        assert!(builds <= faces, "{builds} builds for {faces} faces");

        let mut fresh = Vec::new();
        let mut fresh_builds = 0;
        for p in points {
            for boundary in [false, true] {
                let query = BrepQuery::of_brep(&fresh_brep);
                let pc = query.point_3d_classify(&k, &mut fresh_brep, p, 1e-6, boundary);
                fresh.push(format!("{pc:?}"));
                fresh_builds += query.face_caches.builds();
            }
        }
        assert_eq!(kept, fresh);
        assert!(
            fresh_builds > builds,
            "{fresh_builds} fresh vs {builds} kept"
        );
        // what the solves may make on the B-rep: tolerances and UV trim curves
        let made = |b: &Brep| {
            let tolerances: Vec<_> = b
                .edges()
                .iter()
                .map(|(_, e)| e.tolerance.to_bits())
                .chain(b.vertices().iter().map(|(_, v)| v.tolerance.to_bits()))
                .collect();
            (tolerances, trim_count(b))
        };
        assert_eq!(made(&kept_brep), made(&fresh_brep));

        // the same points again: every cache is kept
        for p in points {
            let _ = query.point_3d_classify(&k, &mut kept_brep, p, 1e-6, false);
        }
        assert_eq!(query.face_caches.builds(), builds);

        // another kernel state (a tolerance) builds them again
        k.tolerances.approx_tol_3d *= 2.0;
        let _ = query.point_3d_classify(&k, &mut kept_brep, points[0], 1e-6, false);
        assert!(query.face_caches.builds() > builds);
    }

    #[test]
    fn lazy_brep_edits_the_callers_brep_or_a_copy() {
        let mut b = Brep::new();
        let v = b.add_vertex(Point3::new(1.0, 2.0, 3.0)).unwrap();

        let mut shared = LazyBrep::from(&b);
        shared.get_mut().unwrap().vertex_mut(v).unwrap().tolerance = 0.5;
        assert_eq!(shared.get().vertex(v).unwrap().tolerance, 0.5);
        drop(shared);
        assert_ne!(b.vertex(v).unwrap().tolerance, 0.5);

        let mut own = LazyBrep::from(&mut b);
        own.get_mut().unwrap().vertex_mut(v).unwrap().tolerance = 0.5;
        drop(own);
        assert_eq!(b.vertex(v).unwrap().tolerance, 0.5);
    }

    #[test]
    fn a_standing_copy_keeps_the_locked_box() {
        let k = Kernel::default();
        let mut b = Brep::new();
        b.add_vertex(Point3::new(1.0, 2.0, 3.0)).unwrap();
        lock_bounding_box(&k, &mut b, false).unwrap();
        let locked = b.locked_bounding_box();
        assert!(locked.is_some());
        assert_eq!(
            b.clone_standing_for_self().unwrap().locked_bounding_box(),
            locked
        );
    }

    #[test]
    fn decimation_attribute_copies_reset_sort_indices() {
        let mut a = decimate_vertex_attribute(7, Behavior::Reference);
        if let AttributeValue::DecimateVertex(d) = a.value_mut() {
            d.sort_index = 9;
            d.vertex_class = PolyVertexClass::Corner;
            d.max_face_error = 0.5;
        }
        let c = a.make_copy();
        assert_eq!((c.attribute_id(), c.behavior()), (7, Behavior::Reference));
        let AttributeValue::DecimateVertex(d) = c.value() else {
            panic!("class lost");
        };
        assert_eq!(
            (d.sort_index, d.vertex_class, d.max_face_error),
            (0, PolyVertexClass::Corner, 0.5)
        );
        assert_eq!(d.vertex_distance, -BIG_DOUBLE);

        let e = quadric_edge_attribute(8, Behavior::Copy);
        let AttributeValue::QuadricEdge(d) = e.make_copy().value().clone() else {
            panic!("class lost");
        };
        assert_eq!(d.sort_index, Some(0));
        assert_eq!(e.type_code(), crate::geom::attribute::type_code::ATTRIBUTE);
    }

    #[test]
    fn evaluates_a_plane() {
        let k = Kernel::default();
        let s = unit_plane();
        let uv = Point2::new(0.25, 0.75);
        let p = evaluate_surface_point(&k, Some(&s), uv).unwrap();
        assert_eq!((p.x, p.y, p.z), (0.25, 0.75, 0.0));
        let n = evaluate_surface_normal(&k, Some(&s), uv).unwrap();
        assert_eq!((n.x, n.y, n.z), (0.0, 0.0, 1.0));
        let (q, du, dv) = evaluate_surface_derivatives(&k, Some(&s), uv).unwrap();
        assert_eq!((q.x, q.y, q.z), (p.x, p.y, p.z));
        assert_eq!(
            (du.x, du.y, du.z, dv.x, dv.y, dv.z),
            (1.0, 0.0, 0.0, 0.0, 1.0, 0.0)
        );
    }

    #[test]
    fn notify_named_primitive_box_builds_nonempty_trees_and_classifies_interior() {
        let mut k = Kernel::default();
        let box_brep =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        assert_eq!(box_brep.naming(), NamingScheme::Notify);

        let query = BrepQuery::of_brep(&box_brep);
        let cache = query.cache(&k, &box_brep).unwrap();
        assert!(cache.vertex_tree().is_some());
        assert!(cache.curve_tree().is_some());
        assert!(cache.surface_tree().is_some());

        let inf = box_brep.infinite_region().unwrap();
        let mut classifier = BrepClassifier::of_brep(&box_brep);
        let inside = classifier
            .point_3d_classify(&k, Point3::new(0.5, 0.5, 0.5), 1e-5, false)
            .unwrap();
        assert_eq!(inside.point_class(), PointClassType::Region);
        let Some(EntityRef::Region(r_in)) = inside.object() else {
            panic!("expected region classification, got {inside:?}");
        };
        assert_ne!(r_in, inf);
        assert_eq!(classifier.brep().region(r_in).unwrap().is_void(), 0);

        let outside = classifier
            .point_3d_classify(&k, Point3::new(2.0, 2.0, 2.0), 1e-5, false)
            .unwrap();
        assert_eq!(outside.point_class(), PointClassType::Region);
        assert_eq!(outside.object(), Some(EntityRef::Region(inf)));
    }

    #[test]
    fn proven_brep_identity_range_scan_matches_full_scan_including_boundary_ids() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 2.0, 2.0, 2.0)
                .unwrap();
        let base = BrepIdentity::of_naming_with_id(BrepId::from_index(0), &b);

        // Helper implementing the reference full scan over `b.geometry_owner_keys()`.
        let full_scan = |b: &Brep| -> std::collections::BTreeMap<EntityRef, ObjectRef> {
            let mut map = std::collections::BTreeMap::new();
            for (&entity, &proven) in b.geometry_owner_keys() {
                let matches_base = match entity {
                    EntityRef::Edge(e) => b
                        .edges()
                        .get(e)
                        .and_then(|edge| edge.curve.as_ref())
                        .and_then(Curve::owner)
                        .is_some_and(|actual| actual == (base.keys)(CacheObject::Edge(e))),
                    EntityRef::Face(f) => b
                        .faces()
                        .get(f)
                        .and_then(|face| face.surface.as_ref())
                        .and_then(Surface::owner)
                        .is_some_and(|actual| actual == (base.keys)(CacheObject::Face(f))),
                    _ => true,
                };
                if !matches_base {
                    map.insert(entity, proven);
                }
            }
            map
        };

        // Case 1: Only non-Face/Edge variants (including numerous Edgeuse entries) differ
        // -> no overrides are recorded.
        let make_ref = |key: u64| ObjectRef {
            type_code: 0,
            key: crate::geom::attribute::ObjectKey(key),
        };
        let non_face_edge_ref = make_ref(0xDEAD_BEEF);
        b.set_geometry_owner_key(
            EntityRef::Brep(BrepId::from_index(0)),
            Some(non_face_edge_ref),
        );
        b.set_geometry_owner_key(
            EntityRef::Shell(crate::topology::ShellId::from_index(0)),
            Some(non_face_edge_ref),
        );
        b.set_geometry_owner_key(
            EntityRef::Loop(crate::topology::LoopId::from_index(0)),
            Some(non_face_edge_ref),
        );
        b.set_geometry_owner_key(
            EntityRef::Vertex(crate::topology::VertexId::from_index(0)),
            Some(non_face_edge_ref),
        );
        for eu in b.edgeuses().ids().collect::<Vec<_>>() {
            b.set_geometry_owner_key(EntityRef::Edgeuse(eu), Some(non_face_edge_ref));
        }
        assert!(full_scan(&b).is_empty());
        let plain = ProvenBrepIdentity::new(base, &b);
        assert!(plain.proven_keys.is_none());

        // Case 2: Override a real face, a real edge (mutating their geometry owners so they
        // differ from `base.keys`), plus boundary indices (`0` and `u32::MAX`) for Face and Edge.
        let f_live = b.faces().ids().next().unwrap();
        let e_live = b.edges().ids().next().unwrap();
        let f_min = FaceId::from_index(0);
        let e_min = crate::topology::EdgeId::from_index(0);
        let f_max = FaceId::from_index(u32::MAX);
        let e_max = crate::topology::EdgeId::from_index(u32::MAX);
        let custom_f0 = make_ref(0x1001);
        let custom_e0 = make_ref(0x2002);
        let custom_fmin = make_ref(0x1005);
        let custom_emin = make_ref(0x2006);
        let custom_fmax = make_ref(0x3003);
        let custom_emax = make_ref(0x4004);
        b.face_mut(f_live)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(Some(custom_f0));
        b.edge_mut(e_live)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .set_owner(Some(custom_e0), None);
        b.set_geometry_owner_key(EntityRef::Face(f_min), Some(custom_fmin));
        b.set_geometry_owner_key(EntityRef::Edge(e_min), Some(custom_emin));
        b.set_geometry_owner_key(EntityRef::Face(f_live), Some(custom_f0));
        b.set_geometry_owner_key(EntityRef::Edge(e_live), Some(custom_e0));
        b.set_geometry_owner_key(EntityRef::Face(f_max), Some(custom_fmax));
        b.set_geometry_owner_key(EntityRef::Edge(e_max), Some(custom_emax));

        let expected = full_scan(&b);
        assert_eq!(expected.get(&EntityRef::Face(f_live)), Some(&custom_f0));
        assert_eq!(expected.get(&EntityRef::Edge(e_live)), Some(&custom_e0));
        assert_eq!(expected.get(&EntityRef::Face(f_max)), Some(&custom_fmax));
        assert_eq!(expected.get(&EntityRef::Edge(e_max)), Some(&custom_emax));

        let proven = ProvenBrepIdentity::new(base, &b);
        let id = proven.identity();
        for f in b.faces().ids().chain([f_min, f_max]) {
            let want = expected
                .get(&EntityRef::Face(f))
                .copied()
                .unwrap_or_else(|| (base.keys)(CacheObject::Face(f)));
            assert_eq!((id.keys)(CacheObject::Face(f)), want);
            assert_eq!(
                (id.keys)(CacheObject::Surface(f)),
                expected
                    .get(&EntityRef::Face(f))
                    .copied()
                    .unwrap_or_else(|| (base.keys)(CacheObject::Surface(f)))
            );
        }
        for e in b.edges().ids().chain([e_min, e_max]) {
            let want = expected
                .get(&EntityRef::Edge(e))
                .copied()
                .unwrap_or_else(|| (base.keys)(CacheObject::Edge(e)));
            assert_eq!((id.keys)(CacheObject::Edge(e)), want);
            assert_eq!(
                (id.keys)(CacheObject::Curve(e)),
                expected
                    .get(&EntityRef::Edge(e))
                    .copied()
                    .unwrap_or_else(|| (base.keys)(CacheObject::Curve(e)))
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
