
    use super::*;
    use crate::curve::line::Line;
    use crate::topology::brep::p2::ArenaNotifyState;
    use crate::topology::brep::p3::new_brep;
    use crate::topology::brep::p8::{create_planar_face_with_3d_curves, FaceBuildEnv};
    use crate::topology::loopuse::notify_ref;
    use crate::topology::topology_traverser::Marks;

    fn add_quad(k: &mut Kernel, b: &mut Brep, pts: [Point3; 4]) -> FaceId {
        let mut state = ArenaNotifyState::default();
        let mut marks = Marks::default();
        let curves: Vec<Curve> = (0..4)
            .map(|i| Curve::from(Line::from_points(pts[i], pts[(i + 1) % 4], 3)))
            .collect();
        let tol = b.tolerance();
        let mut env = state.env(None);
        let this_face = |f: FaceId| notify_ref(EntityRef::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &this_face,
        };
        let made = create_planar_face_with_3d_curves(k, b, None, &curves, tol, &mut fenv).unwrap();
        b.refresh_cached_topology();
        made.unwrap()
    }

    fn vertex_at(b: &Brep, face: FaceId, p: Point3) -> VertexId {
        let mut found = None;
        for &v in b.vertex_list() {
            let faces = vertex::faces(b, v).unwrap();
            if faces.contains(&face) && b.vertex(v).unwrap().point.distance(p) < 1e-9 {
                found = Some(v);
                break;
            }
        }
        found.unwrap()
    }

    /// The six loose faces of a unit cube merged by [`merge_offset_after`] with `unify`.
    fn merge_loose_cube(unify: impl FnOnce(&Kernel, &mut Brep) -> Result<()>) -> Result<Brep> {
        use super::super::attributes;
        use crate::geom::attribute::AttributeStore;
        use crate::topology::brep::p3::rebind_geometry_owners;
        use crate::topology::{BrepId, NamingScheme};

        let mut k = Kernel::default();
        let mut b = new_brep(&mut k, 10.0, 1e-5).unwrap();
        bp2::set_tolerance(&k, &mut b, 1e-5, false, true).unwrap();
        b.set_editing_enabled(true);
        let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
        for quad in [
            [p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.)],
            [p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)],
            [p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)],
            [p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.), p(1., 1., 0.)],
            [p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.), p(0., 1., 0.)],
            [p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)],
        ] {
            add_quad(&mut k, &mut b, quad);
        }
        // the faces and their geometry named by the result identities, as the offset names its own
        rebind_geometry_owners(&mut b, notify_ref, attributes::result_key).unwrap();
        b.set_naming(NamingScheme::Caller);
        let result_brep = attributes::result_key(EntityRef::Brep(BrepId::from_index(0)));
        b.set_key(result_brep.key);
        let mut records = attributes::simple_records(&b);
        let mut store = AttributeStore::default();
        let mut notifications = OffsetNotifications {
            records: &mut records,
            attributes: &mut store,
            original_key_of: &attributes::original_key,
            result_key_of: &attributes::result_key,
            original_curve_ref: &attributes::original_curve,
            result_curve_ref: &attributes::result_curve,
            boolean_source_lists: &attributes::source_lists,
            result_brep,
            merge_identities: Some(&attributes::SimpleIdentities),
        };
        let none = Relation::default();
        merge_offset_after(&mut k, b, 1e-5, &none, &[], &mut notifications, unify).0
    }

    #[test]
    fn a_failed_tolerance_step_leaves_the_merge_as_it_was_and_a_cancel_stops_it() {
        let counts = |b: &Brep| {
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len(),
            )
        };
        // without the step: the cube's own 6 faces, 12 edges and 8 corners
        let without = merge_loose_cube(|_, _| Ok(())).unwrap();
        assert_eq!(counts(&without), (6, 12, 8));
        let failed =
            merge_loose_cube(|_, _| Err(SolidError::invalid_input("test", "no answer"))).unwrap();
        assert_eq!(counts(&failed), counts(&without));
        let tolerances = |b: &Brep| {
            b.vertex_list()
                .iter()
                .map(|&v| b.vertex(v).unwrap().tolerance.to_bits())
                .collect::<Vec<_>>()
        };
        assert_eq!(tolerances(&failed), tolerances(&without));

        let stopped = merge_loose_cube(|_, _| Err(SolidError::cancelled("test")));
        assert!(stopped.is_err_and(|e| e.is_cancelled()));
    }

    #[test]
    fn unify_coincident_vertex_tolerances_shares_across_faces_and_respects_clearance() {
        let mut k = Kernel::default();
        let mut b = new_brep(&mut k, 10.0, 1e-5).unwrap();
        bp2::set_tolerance(&k, &mut b, 1e-5, false, true).unwrap();
        b.set_editing_enabled(true);

        // Two unmerged faces sharing a corner at (0, 0, 0): wall holds 2e-5 there, floor holds 1e-5.
        let wall = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 1.0),
                Point3::new(0.0, 0.0, 1.0),
            ],
        );
        let floor = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ],
        );
        // A third face whose corner at (0, 0, 0) has a 2.5e-5 short edge: raising it to 2e-5
        // would reach the far 1e-5 vertex (2e-5 + 1e-5 >= 2.5e-5) and must be skipped.
        let sliver = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(-2.5e-5, 0.0, 0.0),
                Point3::new(-2.5e-5, 0.0, 1.0),
                Point3::new(0.0, 0.0, 1.0),
            ],
        );
        // A fourth face shifted 2e-5 (> body_tol 1e-5) from the origin must not be raised.
        let apart = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, -2.0e-5, 0.0),
                Point3::new(1.0, -2.0e-5, 0.0),
                Point3::new(1.0, -1.0, 0.0),
                Point3::new(0.0, -1.0, 0.0),
            ],
        );

        let v_wall = vertex_at(&b, wall, Point3::new(0.0, 0.0, 0.0));
        let v_floor = vertex_at(&b, floor, Point3::new(0.0, 0.0, 0.0));
        let v_floor_other = vertex_at(&b, floor, Point3::new(1.0, 0.0, 0.0));
        let v_sliver = vertex_at(&b, sliver, Point3::new(0.0, 0.0, 0.0));
        let v_apart = vertex_at(&b, apart, Point3::new(0.0, -2.0e-5, 0.0));

        vertex::set_tolerance(&mut b, v_wall, 2.0e-5, true, false).unwrap();
        unify_coincident_vertex_tolerances(&k, &mut b).unwrap();

        assert_eq!(b.vertex(v_wall).unwrap().tolerance, 2.0e-5);
        assert_eq!(b.vertex(v_floor).unwrap().tolerance, 2.0e-5);
        assert_eq!(b.vertex(v_floor_other).unwrap().tolerance, 1.0e-5);
        assert_eq!(b.vertex(v_sliver).unwrap().tolerance, 1.0e-5);
        assert_eq!(b.vertex(v_apart).unwrap().tolerance, 1.0e-5);
    }

    #[test]
    fn unify_coincident_vertex_tolerances_guards_nonincident_face_corners_and_uses_applied_tols() {
        let mut k = Kernel::default();
        let mut b = new_brep(&mut k, 10.0, 1e-5).unwrap();
        bp2::set_tolerance(&k, &mut b, 1e-5, false, true).unwrap();
        b.set_editing_enabled(true);

        // Concave dart quad: corner (0, 0) has incident edges of length 1, but its nonadjacent
        // corner (3e-5, 3e-5) is only ~4.24e-5 away, so a 5e-5 raise must be refused.
        let dart = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(3.0e-5, 3.0e-5, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ],
        );
        let dart_wall = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, -1.0, 0.0),
                Point3::new(0.0, -1.0, 1.0),
                Point3::new(0.0, 0.0, 1.0),
            ],
        );
        // Strip whose two front corners at y = 5 are 3.5e-5 apart: both nominate 2e-5 (2e-5 + 2e-5
        // = 4e-5 >= 3.5e-5, so both cannot grow together, while one growing to 2e-5 beside the
        // other's stored 1e-5 fits since 2e-5 + 1e-5 = 3e-5 < 3.5e-5).
        let strip = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 5.0, 0.0),
                Point3::new(3.5e-5, 5.0, 0.0),
                Point3::new(3.5e-5, 6.0, 0.0),
                Point3::new(0.0, 6.0, 0.0),
            ],
        );
        let wall_a = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(0.0, 5.0, 0.0),
                Point3::new(0.0, 5.0, 1.0),
                Point3::new(-1.0, 5.0, 1.0),
                Point3::new(-1.0, 5.0, 0.0),
            ],
        );
        let wall_b = add_quad(
            &mut k,
            &mut b,
            [
                Point3::new(3.5e-5, 5.0, 0.0),
                Point3::new(1.0, 5.0, 0.0),
                Point3::new(1.0, 5.0, 1.0),
                Point3::new(3.5e-5, 5.0, 1.0),
            ],
        );

        let v_dart = vertex_at(&b, dart, Point3::new(0.0, 0.0, 0.0));
        let v_dart_wall = vertex_at(&b, dart_wall, Point3::new(0.0, 0.0, 0.0));
        let v_strip_a = vertex_at(&b, strip, Point3::new(0.0, 5.0, 0.0));
        let v_strip_b = vertex_at(&b, strip, Point3::new(3.5e-5, 5.0, 0.0));
        let v_wall_a = vertex_at(&b, wall_a, Point3::new(0.0, 5.0, 0.0));
        let v_wall_b = vertex_at(&b, wall_b, Point3::new(3.5e-5, 5.0, 0.0));

        vertex::set_tolerance(&mut b, v_dart_wall, 5.0e-5, true, false).unwrap();
        vertex::set_tolerance(&mut b, v_wall_a, 2.0e-5, true, false).unwrap();
        vertex::set_tolerance(&mut b, v_wall_b, 2.0e-5, true, false).unwrap();

        unify_coincident_vertex_tolerances(&k, &mut b).unwrap();

        // Dart corner stays 1e-5 because 5e-5 would reach the nonadjacent corner (3e-5, 3e-5).
        assert_eq!(b.vertex(v_dart).unwrap().tolerance, 1.0e-5);
        // On the 3.5e-5 strip edge, exactly one corner grows to 2e-5 and the other stays 1e-5.
        let t_a = b.vertex(v_strip_a).unwrap().tolerance;
        let t_b = b.vertex(v_strip_b).unwrap().tolerance;
        assert!(t_a + t_b < 3.5e-5, "t_a={t_a} t_b={t_b}");
        assert!((t_a == 2.0e-5 && t_b == 1.0e-5) || (t_a == 1.0e-5 && t_b == 2.0e-5));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
