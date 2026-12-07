
    use super::*;
    use crate::geom::extent2d::Extent2d;

    #[derive(Default)]
    struct Trace {
        pairs: Vec<(Option<i64>, Option<i64>)>,
        fail: bool,
        undefined: bool,
        unported: bool,
        observed: Option<(bool, u64, BooleanOperation)>,
    }
    impl BooleanDriver for Trace {
        type Operand = i64;
        fn same_operand(&self, left: &i64, right: &i64) -> bool {
            left == right
        }
        fn construct(
            &mut self,
            _k: &mut Kernel,
            a: &mut Option<i64>,
            b: &mut Option<i64>,
            tolerance: f64,
            angle: f64,
            _options: Option<&MergeOptions>,
        ) -> Result<()> {
            assert_eq!((tolerance, angle), (0.0, 0.0));
            self.pairs.push((*a, *b));
            Ok(())
        }
        fn manifold_boolean(
            &mut self,
            _k: &mut Kernel,
            a: &mut Option<i64>,
            b: &mut Option<i64>,
            manifold: &mut bool,
            lamina: &mut u64,
            operation: BooleanOperation,
            _lock: Option<&mut MarkLock>,
        ) -> Result<Option<i64>> {
            self.observed = Some((*manifold, *lamina, operation));
            if self.fail {
                return Err(SolidError::null_pointer("test driver failure"));
            }
            if self.undefined {
                return Err(SolidError::invalid_input(
                    OP,
                    "test driver undefined behaviour",
                ));
            }
            if self.unported {
                return Err(SolidError::unported("test driver", "test.unit"));
            }
            let a = a.take().unwrap();
            let b = b.take().unwrap();
            Ok(Some(a - b))
        }
    }

    /// Only the calls before and at `IntersectInsertRelate` are reachable: it fails.
    impl PiecewiseAccess for Trace {
        type Surface = i64;
        fn operands(&self) -> (Option<i64>, Option<i64>) {
            (Some(1), Some(2))
        }
        fn set_operands(&mut self, _primary: Option<i64>, _other: Option<i64>) {
            unreachable!("set_operands after a failed IntersectInsertRelate")
        }
        fn surfaces(&self, _brep: i64) -> Result<Vec<i64>> {
            Ok(vec![7])
        }
        fn intersect_insert_relate(&mut self, _k: &mut Kernel) -> Result<()> {
            self.pairs.push((None, None));
            Err(SolidError::sm_err("test::imprint"))
        }
        fn clear_relationships(&mut self) -> Result<()> {
            unreachable!("clear_relationships after a failed IntersectInsertRelate")
        }
        fn set_subset(&mut self, _surfaces: &[i64]) {
            unreachable!("set_subset after a failed IntersectInsertRelate")
        }
        fn surface_map(&mut self, _surface: i64, _only_if_missing: bool) -> Result<()> {
            unreachable!("surface_map after a failed IntersectInsertRelate")
        }
        fn surface_map_users(&self, _surface: i64) -> Result<Option<Vec<i64>>> {
            unreachable!("surface_map_users after a failed IntersectInsertRelate")
        }
        fn new_face_brep(&mut self, _k: &mut Kernel, _source: i64) -> Result<i64> {
            unreachable!("new_face_brep after a failed IntersectInsertRelate")
        }
        fn manifold_flag(&self) -> bool {
            unreachable!("manifold_flag after a failed IntersectInsertRelate")
        }
        fn set_controls(&mut self, _manifold: bool, _wires: bool, _lamina: u64) {
            unreachable!("set_controls after a failed IntersectInsertRelate")
        }
        fn process_wires(&mut self, _k: &mut Kernel, _lock: &MarkLock) -> Result<()> {
            unreachable!("process_wires after a failed IntersectInsertRelate")
        }
        fn release_marks(&mut self, _k: &mut Kernel, _lock: &mut MarkLock) -> Result<()> {
            unreachable!("release_marks after a failed IntersectInsertRelate")
        }
        fn register_empty_ssi(&mut self, _skip: i64, _user: i64) -> Result<()> {
            unreachable!("register_empty_ssi after a failed IntersectInsertRelate")
        }
        fn clear_existing_ssi(&mut self) -> Result<()> {
            unreachable!("clear_existing_ssi after a failed IntersectInsertRelate")
        }
        fn notify_pre_edit(&mut self, _k: &mut Kernel, _primary: i64) -> Result<()> {
            unreachable!("notify_pre_edit after a failed IntersectInsertRelate")
        }
        fn delete_other(&mut self, _k: &mut Kernel) -> Result<()> {
            unreachable!("delete_other after a failed IntersectInsertRelate")
        }
    }

    #[test]
    fn piecewise_merge_ends_on_a_failed_intersect_insert_relate() {
        // af8db37 (#372): a failed imprint leaves both B-reps half edited; the merge
        // went on to relate, classify and merge them
        let mut k = Kernel::default();
        let mut driver = Trace::default();
        let error = piecewise_merge(&mut k, &mut driver, None, false, false).unwrap_err();
        assert!(matches!(error, SolidError::Upstream { .. }), "{error:?}");
        assert_eq!(driver.pairs, [(None, None)]);
    }
    #[test]
    fn planar_boolean_back_edge_reaches_intersector_and_checks_null_output() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::plane::Plane;
        use crate::topology::{Face, ShellId};
        let planar = || {
            let mut brep = Brep::new();
            let mut face = Face::new(ShellId::from_index(0));
            face.uv_domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
            let mut plane = Plane::create_canonical(&Axis2Placement::default()).unwrap();
            plane.adjust_step_uv_domain(&face.uv_domain).unwrap();
            face.surface = Some(Surface::from(plane));
            brep.add_face_record(face).unwrap();
            brep
        };
        for operation in [
            BooleanOperation::Intersection,
            BooleanOperation::Union,
            BooleanOperation::ExclusiveOr,
            BooleanOperation::Difference,
            BooleanOperation::Merge,
        ] {
            let mut kernel = Kernel::default();
            kernel.context.set_doing_boolean(true);
            let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&Brep::new());
            let result = boolean_2d(
                &mut kernel,
                planar(),
                planar(),
                operation,
                Some(&mut state.env(None)),
            );
            // IntersectInsertRelate runs (the edge-less fixture faces relate nothing);
            // copying an unrelated B face then needs its face use, which a bare face
            // record lacks, so Union, ExclusiveOr and Merge stop there. Intersection
            // deletes A's unrelated face, which a bare face record cannot do either: upstream
            // went on without the delete, the fork returns its failure (c8f6a31,
            // `Boolean2D`'s `SER( sTI.DeleteFaces(sDelFaces) )`)
            let copies = matches!(
                operation,
                BooleanOperation::Union | BooleanOperation::ExclusiveOr | BooleanOperation::Merge
            );
            if operation == BooleanOperation::Intersection {
                assert!(
                    matches!(
                        result,
                        Err(SolidError::InvalidInput {
                            operation: "boolean::topology_intersector::p2::delete_faces",
                            ..
                        })
                    ),
                    "{operation:?}: {result:?}"
                );
            } else if copies {
                assert!(
                    matches!(
                        result,
                        Err(SolidError::InvalidInput {
                            operation: "topology::face::p2",
                            ..
                        })
                    ),
                    "{operation:?}: {result:?}"
                );
            } else {
                // Intersection and Difference delete faces instead, and deleting a bare
                // face record needs its upward face use: upstream ignores that status and
                // the fork passes it on (WR-658, tangency-labs/smlib e7ebc8d)
                assert!(
                    matches!(&result, Err(e) if e.operation() == "topology::brep::p3"
                        && e.sm_status() == Some(1006)),
                    "{operation:?}: {result:?}"
                );
            }
            assert!(kernel.context.doing_boolean());
        }
        let mut kernel = Kernel::default();
        let result = boolean_2d(
            &mut kernel,
            Brep::new(),
            planar(),
            BooleanOperation::Difference,
            None,
        );
        let error = result.unwrap_err();
        assert_eq!(error.operation(), OP);
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            "boolean::merge::p3: an operand of the planar Boolean has no faces, so it made no \
             result B-rep"
        );
        assert!(!kernel.context.doing_boolean());
    }

    /// The bounded unit-square plane `z = height` (`SmPlane(origin, X, Y, scale, domain)`).
    fn square_plane(height: f64) -> Surface {
        Surface::from(crate::surface::plane::Plane::new(
            crate::math::Vec3::new(0.0, 0.0, height),
            crate::math::Vec3::new(1.0, 0.0, 0.0),
            crate::math::Vec3::new(0.0, 1.0, 0.0),
            crate::math::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    /// The bounded unit-square plane `x0 <= x <= x0 + 1`, `0 <= y <= 1`, `z = 0`.
    fn square_plane_from(x0: f64) -> Surface {
        Surface::from(crate::surface::plane::Plane::new(
            crate::math::Vec3::new(x0, 0.0, 0.0),
            crate::math::Vec3::new(1.0, 0.0, 0.0),
            crate::math::Vec3::new(0.0, 1.0, 0.0),
            crate::math::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    /// The whole unit sphere about the origin.
    fn unit_sphere(k: &Kernel) -> Surface {
        Surface::from(
            crate::surface::sphere::Sphere::new(
                k,
                crate::math::Vec3::ZERO,
                crate::math::Vec3::new(1.0, 0.0, 0.0),
                crate::math::Vec3::new(0.0, 1.0, 0.0),
                Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
                1.0,
                crate::surface::sphere::SphereOptions {
                    swap_uv: false,
                    inside_out: false,
                    circle_nurb: None,
                },
            )
            .unwrap(),
        )
    }

    /// `BooleanLists` copies its surface operands with the virtual `Copy` (WR-196): each
    /// surface makes a face over its natural domain, a list of planes is recognised as
    /// planar and takes the planar 2D path, whose outputs are copies of the derived
    /// surfaces; a list with B-reps never reads its surfaces.
    #[test]
    fn surface_lists_copy_each_surface_whole() {
        let mut k = Kernel::default();
        let (brep, planar) =
            list_operand(&mut k, &[], &[square_plane(0.0), square_plane(2.0)]).unwrap();
        assert!(planar);
        assert_eq!(bp::faces(&brep, None).unwrap().len(), 2);
        // the last surface's kind decides (upstream: "we hope they are all the same")
        let sphere = unit_sphere(&k);
        let (brep, planar) = list_operand(&mut k, &[], &[square_plane(0.0), sphere]).unwrap();
        assert!(!planar);
        assert_eq!(bp::faces(&brep, None).unwrap().len(), 2);
        // two unit squares overlapping in [0.5, 1] x [0, 1]: each output plane spans one
        // region of the result, [x0, x1] x [0, 1] at z = 0, from its natural domain
        let regions: [(i32, &[(f64, f64)]); 5] = [
            (0, &[(0.5, 1.0)]),
            (1, &[(0.0, 1.5)]),
            (2, &[(0.0, 0.5), (1.0, 1.5)]),
            (3, &[(0.0, 0.5)]),
            (4, &[(1.0, 1.5)]),
        ];
        for (operation, expected) in regions {
            let result = boolean_lists(
                &mut k,
                &[],
                &[square_plane_from(0.0)],
                &[],
                &[square_plane_from(0.5)],
                operation,
                None,
            )
            .unwrap();
            assert!(result.breps.is_empty(), "operation {operation}");
            let mut spans = Vec::new();
            for surface in &result.surfaces {
                assert!(
                    surface.is_kind_of(PLANE_TYPE).unwrap(),
                    "operation {operation}"
                );
                let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
                let low = surface.evaluate_point(&k, domain.min()).unwrap();
                let high = surface.evaluate_point(&k, domain.max()).unwrap();
                assert_eq!([low.y, low.z, high.y, high.z], [0.0, 0.0, 1.0, 0.0]);
                spans.push((low.x, high.x));
            }
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(spans, expected, "operation {operation}");
        }
        // a list ending in a plane is planar whatever comes before it, so the planar path
        // refuses a sphere in it
        let sphere = unit_sphere(&k);
        let result = boolean_lists(
            &mut k,
            &[],
            &[sphere, square_plane_from(0.0)],
            &[],
            &[square_plane_from(0.5)],
            1,
            None,
        );
        assert!(
            matches!(result, Err(SolidError::InvalidInput { .. })),
            "{result:?}"
        );
        // an operation BooleanLists does not know is refused once both lists are built
        let result = boolean_lists(
            &mut k,
            &[],
            &[square_plane(0.0)],
            &[],
            &[square_plane(1.0)],
            -1,
            None,
        );
        assert!(
            matches!(result, Err(SolidError::InvalidInput { operation: OP, .. })),
            "{result:?}"
        );
        // a list with a B-rep ignores its surfaces
        let (brep, planar) = list_operand(&mut k, &[Brep::new()], &[square_plane(0.0)]).unwrap();
        assert!(!planar);
        assert!(bp::faces(&brep, None).unwrap().is_empty());
    }

    #[test]
    fn fold_order_is_last_to_first_and_validation_preserves_input() {
        let mut k = Kernel::default();
        let mut driver = Trace::default();
        let mut input = vec![1, 2, 3];
        assert!(merge_breps(&mut k, &mut input, 4, None, &mut driver).is_err());
        assert_eq!(input, [1, 2, 3]);
        assert!(driver.pairs.is_empty());
        let mut duplicates = vec![1, 2, 1];
        assert!(merge_breps(&mut k, &mut duplicates, 0, None, &mut driver).is_err());
        assert_eq!(duplicates, [1, 2, 1]);
        assert!(driver.pairs.is_empty());
        assert_eq!(
            merge_breps(&mut k, &mut input, 2, None, &mut driver).unwrap(),
            0
        );
        assert!(input.is_empty());
        assert_eq!(driver.pairs, [(Some(3), Some(2)), (Some(1), Some(1))]);
    }
    #[test]
    fn forest_reorders_leaves_appends_unused_and_keeps_null_slots() {
        let mut k = Kernel::default();
        let mut driver = Trace::default();
        let mut input = vec![Some(11), Some(22), Some(33), Some(44)];
        boolean_trees(&mut k, &mut input, &[2, 0, 2], None, &mut driver).unwrap();
        assert_eq!(input, [Some(33), Some(11), None, Some(22), Some(44)]);
        assert!(driver.pairs.is_empty());
    }
    #[test]
    fn tree_errors_keep_consumed_input_slots_and_map_only_ordinary_failures() {
        let mut k = Kernel::default();
        let mut driver = Trace {
            fail: true,
            ..Trace::default()
        };
        let mut input = vec![Some(1), Some(2), Some(3)];
        let error = boolean_trees(&mut k, &mut input, &[0, 1, -1], None, &mut driver).unwrap_err();
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(error.kind(), crate::error::ErrorKind::Failed);
        // the failed Boolean is kept as the cause of the generic failure
        assert!(error.cause().is_some(), "{error:?}");
        assert_eq!(input, [None, None, Some(3)]);
        // an Unported failure passes through unmapped
        let mut driver = Trace {
            unported: true,
            ..Trace::default()
        };
        let mut input = vec![Some(1), Some(2)];
        let error = boolean_trees(&mut k, &mut input, &[0, 1, -1], None, &mut driver).unwrap_err();
        assert!(error.is_unported());
        // so does the port's report of upstream undefined behaviour (InvalidInput)
        let mut driver = Trace {
            undefined: true,
            ..Trace::default()
        };
        let mut input = vec![Some(1), Some(2)];
        let error = boolean_trees(&mut k, &mut input, &[0, 1, -1], None, &mut driver).unwrap_err();
        assert!(matches!(error, SolidError::InvalidInput { .. }));
        // the real engine's ordinary failure (empty operands) is mapped too
        let mut driver = DependencyMerge::default();
        let mut input = vec![Some(Brep::new()), Some(Brep::new())];
        let error = boolean_trees(&mut k, &mut input, &[0, 1, -1], None, &mut driver).unwrap_err();
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(error.kind(), crate::error::ErrorKind::Failed);
        // the failed Boolean is kept as the cause of the generic failure
        assert!(error.cause().is_some(), "{error:?}");
        assert_eq!(input.len(), 2);
        assert!(input.iter().all(Option::is_none));
    }
    #[test]
    fn dependency_merge_runs_manifold_boolean_on_a_constructed_engine() {
        let mut k = Kernel::default();
        let call = |driver: &mut DependencyMerge, k: &mut Kernel, other: Option<Brep>| {
            let mut primary = Some(Brep::new());
            let mut other = other;
            let result = non_manifold_boolean(
                k,
                driver,
                &mut primary,
                &mut other,
                &mut true,
                &mut 0,
                BooleanOperation::Union,
            );
            (result, primary.is_some(), other.is_some())
        };
        let (result, ..) = call(&mut DependencyMerge::default(), &mut k, Some(Brep::new()));
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert!(DependencyMerge::default().into_engine().is_none());
        // Retained state the owner moved in, and its options, survive the calls.
        let mut intersector = KernelManifoldIntersector::new(0).unwrap();
        let options = MergeOptions::new(true, false, false, true, true);
        intersector.merge.set_merge_options(Some(&options));
        let mut state = ManifoldState::default();
        state.other_components.push(Brep::new());
        state.intersection_loop_closed = false;
        let mut driver = DependencyMerge::with_engine(MergeEngine {
            intersector,
            state,
            attributes: AttributeStore::default(),
        });
        // merge_p4 checks both operands (NER) before touching either.
        let (result, ..) = call(&mut driver, &mut k, None);
        let error = result.unwrap_err();
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        // The union of two empty operands completes: the primary becomes the result.
        let (result, primary, other) = call(&mut driver, &mut k, Some(Brep::new()));
        assert!(matches!(result, Ok(Some(ref b)) if b.faces().is_empty()));
        assert!(!primary && other);
        let engine = driver.into_engine().unwrap();
        assert_eq!(engine.intersector.intersect_lamina_edges(), 1);
        assert_eq!(engine.intersector.merge.options, options);
        assert_eq!(engine.state.other_components.len(), 1);
        // the run starts its intersection loop state afresh
        assert!(engine.state.intersection_loop_closed);
    }
    #[test]
    fn construct_builds_the_engine_manifold_boolean_runs_on() {
        let mut k = Kernel::default();
        let options = MergeOptions::new(true, false, false, true, true);
        let mut driver = DependencyMerge::default();
        let mut primary = Some(Brep::new());
        let mut other = Some(Brep::new());
        driver
            .construct(&mut k, &mut primary, &mut other, 1e-3, 0.0, Some(&options))
            .unwrap();
        let engine = driver.engine().unwrap();
        assert_eq!(engine.intersector.merge.options, options);
        assert_eq!(engine.intersector.merge.manifold_boolean, Some(true));
        assert_eq!(
            engine.intersector.merge.intersection_loop_closed,
            Some(true)
        );
        assert!(engine.state.intersection_loop_closed);
        // The constructed engine runs merge_p4's ManifoldBoolean to completion on the
        // empty operands.
        let result = non_manifold_boolean(
            &mut k,
            &mut driver,
            &mut primary,
            &mut other,
            &mut true,
            &mut 0,
            BooleanOperation::Union,
        );
        assert!(result.is_ok(), "{result:?}");
        let mut none = None;
        let error = DependencyMerge::default()
            .construct(&mut k, &mut none, &mut other, 1e-3, 0.0, None)
            .unwrap_err();
        assert!(matches!(error, SolidError::InvalidInput { .. }));
    }
    #[test]
    fn nonmanifold_restores_flag_on_failure_but_retains_lamina_mode() {
        let mut k = Kernel::default();
        let mut driver = Trace {
            fail: true,
            ..Trace::default()
        };
        let mut manifold = true;
        let mut lamina = 3;
        let error = non_manifold_boolean(
            &mut k,
            &mut driver,
            &mut Some(1),
            &mut Some(2),
            &mut manifold,
            &mut lamina,
            BooleanOperation::Difference,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            SolidError::Upstream {
                code: crate::error::SM_ERR_NULL_POINTER,
                ..
            }
        ));
        assert_eq!(
            driver.observed,
            Some((false, 1, BooleanOperation::Difference))
        );
        assert!(manifold);
        assert_eq!(lamina, 1);
    }
    #[test]
    fn unknown_operator_constructs_before_rejection_and_underflow_does_not() {
        let mut k = Kernel::default();
        let mut driver = Trace::default();
        let mut input = vec![Some(1), Some(2)];
        assert!(boolean_trees(&mut k, &mut input, &[0, 1, -7], None, &mut driver).is_err());
        assert_eq!(driver.pairs, [(Some(1), Some(2))]);
        let mut input = vec![Some(1)];
        driver.pairs.clear();
        assert!(boolean_trees(&mut k, &mut input, &[0, -1, 100], None, &mut driver).is_err());
        assert!(driver.pairs.is_empty());
    }

    /// `combine_brep` (`MergeBrep` into the list's copy of its first B-rep) seeds the
    /// source's own attributes itself, so `topology::brep::p3::merge_brep` lends nothing
    /// more: each face and edge of a two-box list ends with exactly its own one list.
    #[test]
    fn list_operand_carries_each_breps_attributes_once() {
        use crate::geom::attribute::{Attribute, Behavior};
        let mut k = Kernel::default();
        let mut breps = Vec::new();
        for (value, x) in [(0_i64, 0.0), (1, 20.0)] {
            let mut b = crate::primitive::api_primitives::create_box(
                &mut k,
                crate::math::Point3::new(x, 0.0, 0.0),
                10.0,
                10.0,
                10.0,
            )
            .unwrap();
            let entities: Vec<EntityRef> = bp::faces(&b, None)
                .unwrap()
                .into_iter()
                .map(EntityRef::Face)
                .chain(
                    bp::edges(&b, None)
                        .unwrap()
                        .into_iter()
                        .map(EntityRef::Edge),
                )
                .collect();
            for e in entities {
                b.add_attribute(e, Attribute::long(7, value, Behavior::Copy))
                    .unwrap();
            }
            breps.push(b);
        }
        let (result, planar) = list_operand(&mut k, &breps, &[]).unwrap();
        assert!(!planar);
        let faces = bp::faces(&result, None).unwrap();
        let edges = bp::edges(&result, None).unwrap();
        assert_eq!((faces.len(), edges.len()), (12, 24));
        let mut values = Vec::new();
        for e in faces
            .into_iter()
            .map(EntityRef::Face)
            .chain(edges.into_iter().map(EntityRef::Edge))
        {
            let list = result.entity_attributes(e);
            assert_eq!(list.len(), 1, "{e:?}");
            values.push(list[0].1.long_value().unwrap());
        }
        values.sort_unstable();
        assert_eq!(values, [vec![0; 18], vec![1; 18]].concat());
        // the operands keep their own, once each
        for b in &breps {
            for f in bp::faces(b, None).unwrap() {
                assert_eq!(b.entity_attributes(EntityRef::Face(f)).len(), 1);
            }
        }
    }

    /// Keeping the record store from one merge to the next changes nothing: boxes and
    /// cylinders (with an attribute on every face) merged one after another make the same
    /// operand, object for object and attribute for attribute (its whole `Debug` dump), and
    /// leave the same records after every merge, as with a store made for each merge. Both
    /// ways with the fixes on and off.
    #[test]
    fn merges_that_keep_their_record_store_make_the_same_operand() {
        use crate::geom::attribute::{Attribute, Behavior};
        use crate::kernel::UpstreamFixes;
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        use crate::topology::topology::NotifyRecords;
        let operand = |fixes: UpstreamFixes, keep: bool| {
            let mut k = Kernel {
                fixes,
                ..Kernel::default()
            };
            let mut breps = Vec::new();
            for i in 0..7_i64 {
                let at = Point3::new(20.0 * i as f64, 0.0, 0.0);
                let mut b = if i % 2 == 0 {
                    create_cylinder(&mut k, at, 4.0, 14.0).unwrap()
                } else {
                    create_box(&mut k, at, 10.0, 10.0, 10.0).unwrap()
                };
                for f in bp::faces(&b, None).unwrap() {
                    b.add_attribute(EntityRef::Face(f), Attribute::long(7, i, Behavior::Copy))
                        .unwrap();
                }
                breps.push(b);
            }
            let (first, rest) = breps.split_first().unwrap();
            let mut result = copy_brep(&mut k, first, None, None, true, true).unwrap();
            let mut kept = NotifyRecords::new();
            let mut after = Vec::new();
            for source in rest {
                let mut fresh = NotifyRecords::new();
                let records = if keep { &mut kept } else { &mut fresh };
                combine_brep_keeping(&mut k, records, &mut result, source, None, None, true)
                    .unwrap();
                after.push(records.clone());
            }
            assert_eq!(bp::faces(&result, None).unwrap().len(), 4 * 3 + 3 * 6);
            // (a kept store names the value whose removals it follows, which gives the
            // B-rep's removal log its tag, as any stitched B-rep has: named here both ways,
            // so the dumps compare everything else)
            let _ = result.removal_tag();
            (format!("{result:?}"), after)
        };
        for fixes in [UpstreamFixes::default(), UpstreamFixes::all()] {
            let (kept, kept_records) = operand(fixes, true);
            let (fresh, fresh_records) = operand(fixes, false);
            assert!(kept == fresh, "the operands differ");
            assert_eq!(kept_records, fresh_records);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
