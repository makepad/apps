
    use super::*;
    use crate::geom::solution_array::ObjectKind;
    use crate::math::det;

    /// A handle: a kind and an index.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct H(u8, u32);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Other
        }
    }

    impl SolutionObject for H {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Other
        }
    }

    const B: H = H(9, 0);
    const OTHER: H = H(9, 1);

    /// The operand-trim copy takes an edge's curve for `MergeEdge`'s copy of the other
    /// edge's curve only by definition (`Curve::same_definition`), never on samples:
    /// a curve that agrees with the other one in points and first derivatives at its
    /// interval's ends and middle, but not between, is refused, as is the same circle
    /// run the other way round (#17285) and a NaN definition. `MergeEdge`'s own copy
    /// (`Curve::copy`) of a B-spline, line and circle is accepted.
    #[test]
    fn operand_trim_copy_accepts_only_the_same_curve_by_definition() {
        use crate::curve::curve::Curve;
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::curve::line::Line;
        use crate::geom::extent1d::Extent1d;
        use crate::math::{Point3, Vec3};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;

        let k = Kernel::default();
        // a clamped cubic over [0, 1] with knots every 0.1: P3's basis function lives on
        // (0, 0.4), so moving P3 changes nothing at 0, 0.5 or 1, not even the first
        // derivatives (those at 0 depend on P0 and P1 only)
        let knots = [
            0.0, 0.0, 0.0, 0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.0, 1.0, 1.0,
        ];
        let cpts = |lift: f64| -> Vec<CPoint> {
            (0..13)
                .map(|i| {
                    let x = f64::from(i);
                    let z = if i == 3 { lift } else { 0.0 };
                    CPoint::from_point(Vec3::new(x, det::sin(x * 0.7), z))
                })
                .collect()
        };
        let spline = |lift: f64| {
            let nurb = NurbCurve::new(cpts(lift), 3, knots.to_vec()).unwrap();
            Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
        };
        let (a, b) = (spline(0.0), spline(1.0e-3));
        for t in [0.0, 0.5, 1.0] {
            assert_eq!(
                a.evaluate(&k, t, 1, t > 0.0, false).unwrap(),
                b.evaluate(&k, t, 1, t > 0.0, false).unwrap(),
                "the two splines must agree at the samples a sampled check would read"
            );
        }
        assert_ne!(
            a.evaluate(&k, 0.2, 0, false, false).unwrap(),
            b.evaluate(&k, 0.2, 0, false, false).unwrap()
        );
        assert!(
            !a.same_definition(&b),
            "a curve equal only at samples is refused"
        );
        assert!(a.same_definition(&a.copy(&k).unwrap()));
        let nan = spline(f64::NAN);
        assert!(!nan.same_definition(&nan.copy(&k).unwrap()), "NaN refuses");

        // the same circle either way round: the same points at 0, 180 and 360 degrees
        let circle = |y: Vec3| {
            let e = Ellipse::new_circle(
                &k,
                Point3::ZERO,
                Vec3::X,
                y,
                Extent1d::from_raw(0.0, 360.0),
                2.0,
                &EllipseOptions::default(),
            )
            .unwrap();
            Curve::from(e)
        };
        let (fwd, rev) = (circle(Vec3::Y), circle(Vec3::new(0.0, -1.0, 0.0)));
        assert!(
            !fwd.same_definition(&rev),
            "a circle run backwards is refused"
        );
        assert!(fwd.same_definition(&fwd.copy(&k).unwrap()));

        let line = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(5.0, 0.0, 0.0),
            3,
        ));
        assert!(line.same_definition(&line.copy(&k).unwrap()));
        assert!(!line.same_definition(&a), "different kinds are refused");
    }

    #[test]
    fn reverse_orientation_maps_unknown_to_same_as_the_macro() {
        assert_eq!(reverse_orientation(OrientType::Same), OrientType::Opposite);
        assert_eq!(reverse_orientation(OrientType::Opposite), OrientType::Same);
        assert_eq!(reverse_orientation(OrientType::Unknown), OrientType::Same);
    }

    #[test]
    fn merge_added_defaults_follow_the_definition_order() {
        let d = MergeAddedOptions::default();
        assert!(d.making_manifold_solid && !d.fast_edge_compare);
        assert!(d.do_region_nesting && d.ignore_problems);
        let f = MERGE_ADDED_FACE_OPTIONS;
        assert!(!f.making_manifold_solid && f.fast_edge_compare);
        assert!(f.do_region_nesting && f.ignore_problems);
    }

    #[test]
    fn constructor_keeps_given_tolerances_and_defaults_the_angle() {
        let brep = Brep::new();
        let other = Brep::new();
        let options = MergeOptions::new(true, false, false, true, true);
        let m = MergeState::with_breps(
            &Kernel::default(),
            (&brep, B),
            Some((&other, OTHER)),
            0.25,
            0.5,
            Some(&options),
        )
        .unwrap();
        assert_eq!(m.intersector.primary_brep(), Some(B));
        assert_eq!(m.intersector.other_brep(), Some(OTHER));
        assert_eq!(
            m.intersector.this_approx_tol_3d().to_bits(),
            0.25f64.to_bits()
        );
        assert_eq!(m.intersector.this_ang_tol_rad().to_bits(), 0.5f64.to_bits());
        assert_eq!(m.options, options);
        assert_eq!(m.tag_id, 0);
        // m_bManifoldBoolean(TRUE), m_bIntersectionLoopClosed(TRUE)
        assert_eq!(m.manifold_boolean, Some(true));
        assert_eq!(m.intersection_loop_closed, Some(true));
        let context_only = MergeState::new(());
        assert_eq!(context_only.manifold_boolean, None);
        assert_eq!(context_only.intersection_loop_closed, None);

        // A zero angle tolerance becomes 20 degrees; a null options pointer keeps the
        // defaults; the other B-rep may be null (the stitch entry points).
        let m = MergeState::with_breps(&Kernel::default(), (&brep, B), None, EFF_ZERO, 0.0, None)
            .unwrap();
        assert_eq!(m.intersector.other_brep(), None);
        assert_eq!(
            m.intersector.this_ang_tol_rad().to_bits(),
            (20.0 * (PI / 180.0)).to_bits()
        );
        assert_eq!(m.options, MergeOptions::default());
        // `-0.0 == 0.0`, so a negative zero is replaced too; other angles are kept.
        let m =
            MergeState::with_breps(&Kernel::default(), (&brep, B), None, 1.0, -0.0, None).unwrap();
        assert_eq!(
            m.intersector.this_ang_tol_rad().to_bits(),
            (20.0 * (PI / 180.0)).to_bits()
        );
        let m =
            MergeState::with_breps(&Kernel::default(), (&brep, B), None, 1.0, -1.0, None).unwrap();
        assert_eq!(
            m.intersector.this_ang_tol_rad().to_bits(),
            (-1.0f64).to_bits()
        );
    }

    #[test]
    fn computed_tolerance_takes_the_smaller_of_brep_and_edge_sizes() {
        // Edgeless B-reps: GetMinEdgeBBoxSize gives the standard 0.001 for both.
        let brep = Brep::new();
        let expected = min2(0.5 * min2(brep.tolerance(), brep.tolerance()), 0.001 * 0.33);
        for tol in [0.0, -1.0, EFF_ZERO / 2.0] {
            let m = MergeState::<TopologyIntersector<H>>::with_breps(
                &Kernel::default(),
                (&brep, B),
                Some((&brep, OTHER)),
                tol,
                0.0,
                None,
            )
            .unwrap();
            assert_eq!(
                m.intersector.this_approx_tol_3d().to_bits(),
                expected.to_bits()
            );
            // Without other B-rep upstream dereferences null.
            let e = MergeState::<TopologyIntersector<H>>::with_breps(
                &Kernel::default(),
                (&brep, B),
                None,
                tol,
                0.0,
                None,
            )
            .unwrap_err();
            assert!(matches!(e, SolidError::InvalidInput { .. }));
        }
    }

    #[test]
    fn wire_construction_uses_the_edge_copy_identity() {
        use crate::curve::line::Line;
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::math::Vec3;
        use crate::topology::topology::Topology;
        use crate::topology::vertex;

        let mut k = Kernel::default();
        let mut b = Brep::new_with_infinite_region().unwrap();
        let (_, start) =
            crate::topology::brep::p2::make_shell_vertex_topology(&mut b, None).unwrap();
        let (_, end) = crate::topology::brep::p2::make_shell_vertex_topology(&mut b, None).unwrap();
        b.vertex_mut(end).unwrap().point = Vec3::X;
        let vertex_key = |e| ObjectRef {
            key: ObjectKey(match e {
                crate::EntityRef::Vertex(v) => u64::from(v.index()),
                crate::EntityRef::Vertexuse(v) => 6_000_000 + u64::from(v.index()),
                _ => 9_000_000,
            }),
            type_code: crate::topology::topology::TYPE,
        };
        let source_key = |_: VertexId| ObjectRef {
            key: ObjectKey(1_000_000),
            type_code: vertex::TYPE,
        };
        let edge_key = |e: EdgeId| ObjectRef {
            key: ObjectKey(2_000_000 + u64::from(e.index())),
            type_code: edge::TYPE,
        };
        let face_key = |_: FaceId| ObjectRef {
            key: ObjectKey(4_000_000),
            type_code: crate::topology::face::p2::TYPE,
        };
        let mut records = crate::topology::topology::NotifyRecords::new();
        let source = ObjectRef {
            key: ObjectKey(3_000_000),
            type_code: edge::TYPE,
        };
        let mut state = Topology::new();
        state.set_all_flags(17);
        records.insert(source.key, state);
        let mut attributes = AttributeStore::new();
        let mut copy = TopologyCopy {
            vertices: VertexCopy {
                records: &mut records,
                attributes: &mut attributes,
                source_key: &source_key,
                destination_key: &vertex_key,
            },
            edge_source_key: &edge_key,
            edge_destination_key: &edge_key,
            face_source_key: &face_key,
            surface_attributes: true,
            face_destination_key: &face_key,
        };
        let curve = Line::create_line_segment(3, Vec3::ZERO, Vec3::X, None).unwrap();
        let edge = make_wire_edge(
            &mut MergeContext::Shared(&mut k),
            &mut b,
            None,
            [start, end],
            Curve::from(curve),
            Extent1d::from_min_max(0.0, 1.0),
            &mut copy,
        )
        .unwrap();
        copy.notify(None, source, edge_key(edge)).unwrap();
        assert_eq!(copy.vertices.records[&edge_key(edge).key].all_flags(), 17);
    }

    /// `MakeFaceuse`'s surface copy carries the source surface's attributes: a reference
    /// `SM_AI_SURFACEMAP` lists both the source surface and its copy as users (as
    /// `PiecewiseMerge`'s `RegisterExistingSSI` needs), and an owner-less surface goes by
    /// its face's arena name.
    #[test]
    fn surface_copy_carries_the_surface_map_attribute_to_a_second_user() {
        use crate::geom::attribute::{ids, Attribute, AttributeStore, Behavior, ObjectKey};
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep_cache::{arena_identity, CacheObject};

        let mut k = Kernel::default();
        let mut other = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let mut brep = create_box(&mut k, Point3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let from_face = other.faces().ids().next().unwrap();
        let to_face = brep.faces().ids().nth(1).unwrap();
        let face_type = crate::topology::face::p2::TYPE;
        let from = ObjectRef {
            key: ObjectKey(7_000_001),
            type_code: face_type,
        };
        let to = ObjectRef {
            key: ObjectKey(8_000_002),
            type_code: face_type,
        };
        let _ = other
            .face_mut(from_face)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(Some(from));
        let _ = brep
            .face_mut(to_face)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(Some(to));

        let mut attributes = AttributeStore::new();
        let map = attributes
            .insert(Attribute::pointer(ids::SURFACEMAP, 0, Behavior::Reference))
            .unwrap();
        attributes.add_attribute(from.key, map).unwrap();

        copy_surface_attributes(&mut attributes, &other, from_face, &brep, to_face).unwrap();
        assert_eq!(
            attributes.find_attribute(to.key, ids::SURFACEMAP),
            Some(map)
        );
        assert_eq!(attributes.users(map).unwrap(), vec![from.key, to.key]);
        // a second copy onto the same surface (the face notification under the same
        // name) adds no second reference
        copy_surface_attributes(&mut attributes, &other, from_face, &brep, to_face).unwrap();
        assert_eq!(attributes.users(map).unwrap(), vec![from.key, to.key]);

        // an owner-less copy goes by its face's arena name
        let _ = brep
            .face_mut(to_face)
            .unwrap()
            .surface
            .as_mut()
            .unwrap()
            .set_owner(None);
        copy_surface_attributes(&mut attributes, &other, from_face, &brep, to_face).unwrap();
        let arena = arena_identity(CacheObject::Face(to_face));
        assert_eq!(
            attributes.find_attribute(arena.key, ids::SURFACEMAP),
            Some(map)
        );
        assert_eq!(
            attributes.users(map).unwrap(),
            vec![from.key, to.key, arena.key]
        );
    }

    #[test]
    fn null_edgeuse_merges_nothing() {
        let mut brep = Brep::new();
        let mut other = Brep::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = crate::geom::attribute::AttributeStore::new();
        let key = |_: VertexId| ObjectRef {
            key: crate::geom::attribute::ObjectKey(1),
            type_code: 0,
        };
        let edge_key = |_: EdgeId| ObjectRef {
            key: crate::geom::attribute::ObjectKey(2),
            type_code: 0,
        };
        let face_key = |_: FaceId| ObjectRef {
            key: crate::geom::attribute::ObjectKey(3),
            type_code: 0,
        };
        let mut copy = TopologyCopy {
            vertices: VertexCopy {
                records: &mut records,
                attributes: &mut attributes,
                source_key: &key,
                destination_key: &|_| ObjectRef {
                    key: crate::geom::attribute::ObjectKey(1),
                    type_code: 0,
                },
            },
            edge_source_key: &edge_key,
            edge_destination_key: &edge_key,
            face_source_key: &face_key,
            surface_attributes: true,
            face_destination_key: &face_key,
        };
        let r = merge_edge(
            &mut Kernel::default(),
            &mut brep,
            &mut other,
            None,
            None,
            &mut Relations::default(),
            &mut copy,
            None,
        )
        .unwrap();
        assert_eq!(r, None);
    }

    #[test]
    fn add_unique_and_remove_first_occurrences_preserve_exact_order() {
        let mut list = vec![3u32, 1, 4, 1, 5];
        let mut seen: BTreeSet<u32> = list.iter().copied().collect();
        for x in [2, 1, 9, 4, 2, 6] {
            add_unique(&mut list, &mut seen, x);
        }
        assert_eq!(list, vec![3, 1, 4, 1, 5, 2, 9, 6]);

        let deleted = [1u32, 9, 99, 3, 1];
        let mut expected = list.clone();
        for f in &deleted {
            if let Some(i) = expected.iter().position(|x| x == f) {
                expected.remove(i);
            }
        }
        remove_first_occurrences(&mut list, &deleted);
        assert_eq!(list, expected);
        assert_eq!(list, vec![4, 5, 2, 6]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
