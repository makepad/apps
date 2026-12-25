
    use super::*;
    use crate::error::{EntityRef, SM_ERR};
    use crate::geom::context::{MarkLock, MarkType};
    use crate::geom::extent2d::Extent2d;
    use crate::math::{Vec3, PI};
    use crate::surface::plane::Plane;
    use crate::surface::surface::Surface;
    use crate::topology::brep::validation::{check_brep, CheckLevel};
    use crate::topology::{Faceuse, FaceuseId, Region, Shell};

    /// check-once: the fold test of a face's offset is proved once. A cylinder's side offset by
    /// 0.5 passes; asked again for the same face, base and distance it reads the kept pass
    /// (one more hit, no new proof); another distance is proved anew. A kernel that keeps no
    /// memo proves every time and gives the same answer.
    #[test]
    fn a_faces_fold_test_is_proved_once_for_its_content() {
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::surface::p2::SurfaceKind;
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            2.0,
            3.0,
        )
        .unwrap();
        let side = bp1::faces(&brep, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                !matches!(
                    face::surface(&brep, f).unwrap().unwrap().kind(),
                    SurfaceKind::Plane(_)
                )
            })
            .expect("a cylinder has a curved side");
        let base = face::surface(&brep, side).unwrap().unwrap().clone();
        let offset = |d: f64| OffsetSurface::new(&k, d, base.clone(), true, 0).unwrap();
        let counts = |k: &Kernel| {
            k.certificates
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .counts()
        };
        let (hits, proofs) = counts(&k);
        refuse_singular_or_folding_offset(&k, &brep, side, &offset(0.5), "test").unwrap();
        assert_eq!(counts(&k), (hits, proofs + 1), "the first ask proves");
        refuse_singular_or_folding_offset(&k, &brep, side, &offset(0.5), "test").unwrap();
        assert_eq!(
            counts(&k),
            (hits + 1, proofs + 1),
            "the same ask reads the pass"
        );
        refuse_singular_or_folding_offset(&k, &brep, side, &offset(0.75), "test").unwrap();
        assert_eq!(
            counts(&k),
            (hits + 1, proofs + 2),
            "another distance proves anew"
        );
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        for _ in 0..2 {
            refuse_singular_or_folding_offset(&off, &brep, side, &offset(0.5), "test").unwrap();
        }
        assert_eq!(counts(&off), (0, 0), "no memo: nothing kept or read");
    }

    /// `faceuse_offset` offsets a box face's plane: a plane parallel to it, `distance` away.
    #[test]
    fn faceuse_offset_of_a_box_face_is_a_plane_at_the_distance() {
        use crate::math::Point2;
        use crate::surface::surface::p2::SurfaceKind;
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let f = bp1::faces(&brep, None).unwrap()[0];
        let faceuse = face::faceuses(&brep, f).unwrap().0.unwrap();
        let SurfaceKind::Plane(source) = face::surface(&brep, f).unwrap().unwrap().kind() else {
            panic!("a box face is a plane");
        };
        let on_source = source.evaluate_point(Point2::new(0.0, 0.0));
        let made = faceuse_offset(&k, &brep, faceuse, 0.25, 1e-6)
            .unwrap()
            .unwrap();
        let SurfaceKind::Plane(made) = made.kind() else {
            panic!("an offset plane stays a plane");
        };
        let [a, b, c] = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]
            .map(|(u, v)| made.evaluate_point(Point2::new(u, v)));
        let normal = (b - a).cross(c - a);
        let normal = normal * (1.0 / normal.length());
        for q in [a, b, c] {
            assert!(((q - on_source).dot(normal).abs() - 0.25).abs() < 1e-12);
        }
    }

    /// T-2004, #22783: the trims the inset reads are settled by their own step, not by what
    /// the meeting-walls check happens to read. A 20 x 20 x 10 block with a 2 x 2 x 2 boss on
    /// top, at a wall of 1: the boss's opposite sides are exactly two walls apart, so the check
    /// finds pairs and runs every query it has (interior points, classification, the wall room),
    /// and the block keeps a cavity. Settling the planar faces' trims builds their trim caches
    /// in place; after it, the check leaves every face (its surface and trim cache) and every
    /// edge use's UV trim curve as they were. It may still fill gap caches, which only memoise
    /// a distance.
    #[test]
    fn after_the_trims_are_settled_the_meeting_walls_check_leaves_the_trims_alone() {
        use crate::boolean::api_brep::boolean_union;
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;
        fn faces(b: &Brep) -> Vec<String> {
            bp1::faces(b, None)
                .unwrap()
                .into_iter()
                .map(|f| format!("{:?}", b.face(f).unwrap()))
                .collect()
        }
        fn trims(b: &Brep) -> Vec<String> {
            b.edgeuses()
                .ids()
                .map(|u| format!("{u:?} {:?}", b.edgeuse(u).unwrap().uv_trim_curve))
                .collect()
        }
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(-10.0, -10.0, 0.0), 20.0, 20.0, 10.0).unwrap();
        let boss = create_box(&mut k, Point3::new(-1.0, -1.0, 10.0), 2.0, 2.0, 2.0).unwrap();
        let mut part = boolean_union(&mut k, block, boss).unwrap();
        let fresh = faces(&part);
        settle_planar_trims(&mut k, &mut part, OP_EXTENDED).unwrap();
        let (settled, settled_trims) = (faces(&part), trims(&part));
        assert_ne!(settled, fresh, "settling built no trim cache");
        let meeting =
            meeting_planar_insets(&mut k, &mut part, &[], 1.0, true, OP_EXTENDED).unwrap();
        assert!(!meeting.pairs.is_empty() && meeting.cavity);
        assert!(faces(&part) == settled, "the check changed a settled face");
        assert!(
            trims(&part) == settled_trims,
            "the check changed an edge use's UV trim curve"
        );
    }

    #[test]
    fn meeting_walls_find_the_thin_cavity_beside_them() {
        use crate::boolean::api_brep::boolean_union;
        use crate::math::Point3;
        use crate::primitive::api_primitives::create_box;

        let mut k = Kernel::default();
        // The pad's two side insets meet. The block keeps a cavity 0.00002 thick.
        let height = 2.00002;
        let block = create_box(&mut k, Point3::ZERO, 20.0, 20.0, height).unwrap();
        let pad = create_box(&mut k, Point3::new(20.0, 9.0, 0.0), 2.0, 2.0, height).unwrap();
        let mut body = boolean_union(&mut k, block, pad).unwrap();
        settle_planar_trims(&mut k, &mut body, OP_EXTENDED).unwrap();
        let shell = meeting_planar_insets(&mut k, &mut body, &[], 1.0, true, OP_EXTENDED).unwrap();
        let offset =
            meeting_planar_insets(&mut k, &mut body, &[], 1.0, false, OP_EXTENDED).unwrap();
        assert_eq!(shell.pairs.len(), 1);
        assert_eq!(shell.pairs[0].2, 2.0);
        assert_eq!(shell.pairs, offset.pairs);
        assert!(shell.cavity);
        assert!(!offset.cavity);
    }

    /// `sm_OrderEdgeusesByBrep`: the B-rep's edge uses come from the end of its
    /// face/face-use/edge-use order, each once; an edge use not in the B-rep goes last.
    #[test]
    fn edgeuses_are_ordered_by_their_brep_then_input_order() {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let mut brep_order = Vec::new();
        for f in bp1::faces(&brep, None).unwrap() {
            let (a, b) = face::faceuses(&brep, f).unwrap();
            for fu in [a, b].into_iter().flatten() {
                brep_order.extend(eu::faceuse_edgeuses(&brep, fu, false, None).unwrap());
            }
        }
        let last = *brep_order.last().unwrap();
        let first = brep_order[0];
        let foreign = [
            EdgeuseId::from_index(900_001),
            EdgeuseId::from_index(900_000),
        ];
        let input = vec![foreign[0], first, foreign[1], last];
        let ordered = order_edgeuses_by_brep(&brep, &input).unwrap();
        assert_eq!(ordered, vec![last, first, foreign[0], foreign[1]]);
    }

    fn fixture_key(entity: EntityRef, namespace: u64) -> ObjectRef {
        let (index, type_code) = match entity {
            EntityRef::Brep(id) => (id.index(), crate::geom::a_object::BREP_TYPE),
            EntityRef::Shell(id) => (id.index(), Shell::type_code()),
            EntityRef::Face(id) => (id.index(), face::TYPE),
            EntityRef::Faceuse(id) => (id.index(), 16022),
            EntityRef::Edge(id) => (id.index(), crate::topology::edge::TYPE),
            EntityRef::Edgeuse(id) => (id.index(), eu::TYPE),
            EntityRef::Vertex(id) => (id.index(), crate::topology::vertex::TYPE),
            EntityRef::Vertexuse(id) => (id.index(), crate::topology::vertexuse::TYPE),
            EntityRef::Loopuse(id) => (id.index(), crate::topology::loopuse::TYPE),
            EntityRef::Region(id) => (id.index(), Region::type_code()),
            EntityRef::Loop(id) => (id.index(), crate::topology::topology::TYPE),
        };
        ObjectRef {
            key: ObjectKey(
                namespace + u64::try_from(type_code).unwrap() * 1_000_000 + u64::from(index),
            ),
            type_code,
        }
    }

    const COPY_IDS: ShellCopyIdentities<'static> = ShellCopyIdentities {
        key_of: &copy_key,
        curve_ref: &|edge, type_code| ObjectRef {
            key: ObjectKey(
                3_000_000_000_000
                    + u64::try_from(type_code).unwrap() * 1_000_000
                    + u64::from(edge.index()),
            ),
            type_code,
        },
        boolean_source_lists: &|region| {
            [0_u64, 1].map(|list| ObjectRef {
                key: ObjectKey(4_000_000_000_000 + list * 1_000_000 + u64::from(region.index())),
                type_code: 0,
            })
        },
    };

    /// The API copied its source and ran the shell on the copy (the copy no longer
    /// defers; the shell's own status is whatever the fixture reaches).
    fn assert_copied(result: &Result<Brep>) {
        assert!(
            !matches!(result, Err(SolidError::Unported { .. })),
            "{result:?}"
        );
    }

    fn copy_key(entity: EntityRef) -> ObjectRef {
        fixture_key(entity, 2_000_000_000_000)
    }

    fn original_key(entity: EntityRef) -> ObjectRef {
        fixture_key(entity, 100_000_000_000)
    }

    fn result_key(entity: EntityRef) -> ObjectRef {
        fixture_key(entity, 200_000_000_000)
    }

    fn result_curve(edge: EdgeId, type_code: i64) -> ObjectRef {
        ObjectRef {
            key: ObjectKey(300_000_000_000 + u64::from(edge.index())),
            type_code,
        }
    }

    fn original_curve(edge: EdgeId, type_code: i64) -> ObjectRef {
        ObjectRef {
            key: ObjectKey(400_000_000_000 + u64::from(edge.index())),
            type_code,
        }
    }

    fn boolean_source_lists(result: bool, region: RegionId) -> [ObjectRef; 2] {
        [0, 1].map(|list| ObjectRef {
            key: ObjectKey(
                500_000_000_000
                    + u64::from(result) * 10_000_000_000
                    + u64::from(region.index()) * 2
                    + list,
            ),
            type_code: 0,
        })
    }

    /// Identities of the merge's new B-reps, disjoint from the fixture keys above
    /// (namespaces from 1000, curves and source lists from 700e9 / 800e9).
    struct MergeBodies;
    impl SweepIdentities for MergeBodies {
        fn topology(&self, brep: BrepId, entity: EntityRef) -> ObjectRef {
            crate::boolean::merge::p4::notification_key(1000 + brep.index(), false, entity)
        }
        fn owned_auxiliary_objects(&self, brep: BrepId, model: &Brep) -> Vec<ObjectKey> {
            model
                .edges()
                .iter()
                .filter(|(_, e)| e.curve.is_some())
                .map(|(edge, _)| merge_curve(brep, edge, 0).key)
                .collect()
        }
        fn curve(
            &self,
            brep: BrepId,
            edge: EdgeId,
            curve: &crate::curve::curve::Curve,
        ) -> ObjectRef {
            merge_curve(brep, edge, curve.type_code())
        }
        fn new_curve(&self, brep: BrepId, edge: EdgeId, type_code: i64) -> Result<ObjectRef> {
            Ok(merge_curve(brep, edge, type_code))
        }
        fn source_lists(&self, brep: BrepId, region: RegionId) -> Result<[ObjectRef; 2]> {
            Ok([0, 1].map(|list| ObjectRef {
                key: ObjectKey(
                    800_000_000_000
                        + u64::from(brep.index()) * 1_000_000_000
                        + u64::from(region.index()) * 2
                        + list,
                ),
                type_code: 0,
            }))
        }
    }

    fn merge_curve(brep: BrepId, edge: EdgeId, type_code: i64) -> ObjectRef {
        ObjectRef {
            key: ObjectKey(
                700_000_000_000 + u64::from(brep.index()) * 1_000_000_000 + u64::from(edge.index()),
            ),
            type_code,
        }
    }

    fn source_brep() -> Brep {
        let mut brep = Brep::new();
        brep.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
        brep
    }

    struct NotificationFixture {
        records: crate::topology::topology::NotifyRecords,
        attributes: AttributeStore,
    }

    impl NotificationFixture {
        fn new(original: &Brep) -> Self {
            let mut records = crate::topology::topology::NotifyRecords::new();
            records.insert(original.key(), Topology::new());
            records.insert(
                result_key(EntityRef::Brep(BrepId::from_index(0))).key,
                Topology::new(),
            );
            let entities = original
                .shells()
                .iter()
                .map(|(id, _)| EntityRef::Shell(id))
                .chain(original.faces().iter().map(|(id, _)| EntityRef::Face(id)))
                .chain(
                    original
                        .faceuses()
                        .iter()
                        .map(|(id, _)| EntityRef::Faceuse(id)),
                )
                .chain(original.edges().iter().map(|(id, _)| EntityRef::Edge(id)))
                .chain(
                    original
                        .edgeuses()
                        .iter()
                        .map(|(id, _)| EntityRef::Edgeuse(id)),
                )
                .chain(
                    original
                        .vertices()
                        .iter()
                        .map(|(id, _)| EntityRef::Vertex(id)),
                )
                .chain(
                    original
                        .vertexuses()
                        .iter()
                        .map(|(id, _)| EntityRef::Vertexuse(id)),
                )
                .chain(
                    original
                        .loopuses()
                        .iter()
                        .map(|(id, _)| EntityRef::Loopuse(id)),
                )
                .chain(
                    original
                        .regions()
                        .iter()
                        .map(|(id, _)| EntityRef::Region(id)),
                );
            for entity in entities {
                records.insert(original_key(entity).key, Topology::new());
            }
            Self {
                records,
                attributes: AttributeStore::default(),
            }
        }

        fn context(&mut self) -> OffsetNotifications<'_> {
            OffsetNotifications {
                records: &mut self.records,
                attributes: &mut self.attributes,
                original_key_of: &original_key,
                result_key_of: &result_key,
                original_curve_ref: &original_curve,
                result_curve_ref: &result_curve,
                boolean_source_lists: &boolean_source_lists,
                result_brep: result_key(EntityRef::Brep(BrepId::from_index(0))),
                merge_identities: Some(&MergeBodies),
            }
        }
    }

    fn executive() -> OffsetExecutive {
        OffsetExecutive::new(OffsetOperation::SolidOffset, 0.125, 1.0e-6)
    }

    fn run_face_prefix(
        exec: &mut OffsetExecutive,
        brep: &mut Brep,
        face: FaceId,
        extended: bool,
    ) -> Result<()> {
        let mut kernel = Kernel::default();
        let mut notifications = NotificationFixture::new(brep);
        exec.allocate_offset_brep(&kernel, &mut notifications.context())?;
        exec.offset_face_prefix(
            &mut kernel,
            brep,
            face,
            extended,
            &mut notifications.context(),
        )
    }

    fn assert_status<T: core::fmt::Debug>(result: Result<T>, code: i32) {
        assert_eq!(result.unwrap_err().sm_status(), Some(code));
    }

    /// The B-rep box (`query.brep`) these paths used to stop at is ported: on the
    /// synthetic operands they now run the merge engine, whose outcome here is not
    /// compared with upstream (success, or an ordinary failure of the engine).
    fn assert_reaches_merge<T: core::fmt::Debug>(result: Result<T>) {
        if let Err(error) = result {
            assert!(
                !error.is_unported() && error.operation().starts_with("boolean::merge"),
                "{error:?}"
            );
        }
    }

    fn assert_dependency<T: core::fmt::Debug>(result: Result<T>, symbol: &str, owner: &str) {
        let error = result.unwrap_err();
        assert!(
            matches!(&error, SolidError::Unported { upstream, unit } if *upstream == symbol && *unit == owner),
            "{error:?}"
        );
    }

    fn one_face(surface: bool) -> (Brep, FaceId) {
        let mut brep = source_brep();
        let region = brep
            .add_region_record(Region {
                in_brep: true,
                is_void: 1,
                ..Region::default()
            })
            .unwrap();
        brep.set_infinite_region(Some(region));
        let shell = brep
            .add_shell_record(Shell {
                region: Some(region),
                ..Shell::default()
            })
            .unwrap();
        brep.region_mut(region).unwrap().shells.push(shell);
        let face = brep.add_face(shell).unwrap();
        let first = brep
            .add_faceuse_record(Faceuse {
                shell: Some(shell),
                face: Some(face),
                orientation: OrientType::Same,
                ..Faceuse::default()
            })
            .unwrap();
        let second = brep
            .add_faceuse_record(Faceuse {
                shell: Some(shell),
                face: Some(face),
                mate: Some(first),
                orientation: OrientType::Opposite,
                ..Faceuse::default()
            })
            .unwrap();
        brep.faceuse_mut(first).unwrap().mate = Some(second);
        let record = brep.face_mut(face).unwrap();
        record.faceuse = Some(first);
        record.uv_domain = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        if surface {
            record.surface = Some(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)));
        }
        (brep, face)
    }

    fn source(brep: &Brep, id: u32) -> BrepRef<'_, BrepId> {
        BrepRef {
            brep,
            handle: BrepId::from_index(id),
        }
    }

    #[test]
    fn one_face_explicitly_sets_infinite_region_and_void_flag() {
        let (brep, face) = one_face(false);
        let shell = brep.face(face).unwrap().shell;
        let region = brep.shell(shell).unwrap().region.unwrap();
        assert_eq!(brep.infinite_region(), Some(region));
        let region = brep.region(region).unwrap();
        assert!(region.in_brep);
        assert_eq!(region.shells.as_slice(), &[shell]);
        assert_eq!(region.is_void(), 1);
    }

    #[test]
    fn extended_domain_selection_preserves_native_branch_order_and_restore_status() {
        let original = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let extension = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let tolerance = crate::math::EFF_ZERO;
        let at_tolerance = Extent2d::from_bounds(-tolerance, 0.0, 1.0, 1.0);
        assert!(at_tolerance.is_contained_by(&original, tolerance));
        let beyond_tolerance = Extent2d::from_bounds(-tolerance * 1.01, 0.0, 1.0, 1.0);
        assert!(!beyond_tolerance.is_contained_by(&original, tolerance));
        let mut restored = false;
        assert_eq!(
            choose_extended_domain(&original, &original, &extension, tolerance, || {
                restored = true;
                Ok(())
            })
            .unwrap(),
            ExtendedDomainChoice::Original
        );
        assert!(restored);

        restored = false;
        let inside = Extent2d::from_bounds(-0.5, -0.5, 1.5, 1.5);
        assert_eq!(
            choose_extended_domain(&inside, &original, &extension, tolerance, || {
                restored = true;
                Ok(())
            })
            .unwrap(),
            ExtendedDomainChoice::Extension
        );
        assert!(!restored);

        let extension_boundary = Extent2d::from_bounds(-1.0, -0.5, 1.5, 1.5);
        assert!(extension_boundary.is_contained_by(&extension, tolerance));
        let outside_extension = Extent2d::from_bounds(-1.0 - tolerance * 1.01, -0.5, 1.5, 1.5);
        assert!(!outside_extension.is_contained_by(&extension, tolerance));

        restored = false;
        let outside = Extent2d::from_bounds(-2.0, -2.0, 3.0, 3.0);
        assert_status(
            choose_extended_domain(&outside, &original, &extension, tolerance, || {
                restored = true;
                Ok(())
            }),
            SM_ERR,
        );
        assert!(restored);

        let restore_error = SolidError::invalid_input(OP_EXTENDED, "restore failed");
        assert!(matches!(
            choose_extended_domain(&outside, &original, &extension, tolerance, || {
                Err(restore_error.clone())
            }),
            Err(SolidError::InvalidInput { .. })
        ));
        let dependency = SolidError::unported("restore", "unit");
        assert!(matches!(
            choose_extended_domain(&outside, &original, &extension, tolerance, || {
                Err(dependency.clone())
            }),
            Err(SolidError::Unported { .. })
        ));
    }

    #[test]
    fn both_offset_paths_stop_at_real_missing_surface_and_restore_boolean_context() {
        for extended in [false, true] {
            let (mut original, _) = one_face(false);
            let mut kernel = Kernel::default();
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            assert!(matches!(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    exec.do_solid_offset(
                        &mut kernel,
                        Some(&mut original),
                        SolidOffsetOptions::default(),
                        &mut notifications.context(),
                    )
                },
                Err(SolidError::InvalidInput { .. })
            ));
            assert!(!kernel.context.doing_boolean());
            let temporary = exec.offset_brep().unwrap();
            assert_eq!(
                temporary.key(),
                result_key(EntityRef::Brep(BrepId::from_index(0))).key
            );
            assert_ne!(temporary.key(), original.key());
            assert_eq!(temporary.regions().len(), 1);
            let (id, region) = temporary.regions().iter().next().unwrap();
            assert_eq!(temporary.infinite_region(), Some(id));
            assert!(region.in_brep);
            assert_eq!(region.is_void(), 1);
            assert!(region.shells.is_empty());
            assert!(temporary.editing_enabled());
            assert_eq!(temporary.tolerance(), exec.approximation_tol_3d());
            assert!(temporary.shells().is_empty());
            assert!(temporary.faces().is_empty());
            assert!(temporary.edges().is_empty());
            assert!(temporary.vertices().is_empty());
        }
    }

    #[test]
    fn allocated_infinite_region_bypasses_p7_none_region_fallback() {
        let mut kernel = Kernel::default();
        let mut exec = executive();
        let mut notifications = NotificationFixture::new(&source_brep());
        exec.allocate_offset_brep(&kernel, &mut notifications.context())
            .unwrap();
        let mut temporary = exec.take_offset_brep().unwrap();
        let region = temporary.infinite_region();
        assert!(region.is_some());
        assert_eq!(
            temporary.key(),
            result_key(EntityRef::Brep(BrepId::from_index(0))).key
        );
        assert!(notifications
            .records
            .contains_key(&result_key(EntityRef::Region(region.unwrap())).key));
        // Nonempty loops pass p7's initial guards. Its curve-count check is after
        // region lookup, so reaching it proves the stale None fallback was skipped.
        let input = FaceCurvesInput {
            loops: vec![3],
            curves_3d: Some(vec![None]),
            orientations: vec![OrientType::Same],
            ..FaceCurvesInput::default()
        };
        let result = make_face_with_curves_with_kernel_context(
            &mut kernel,
            &mut temporary,
            region,
            input,
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
            &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
            OrientType::Same,
            None,
            &|face| result_key(EntityRef::Face(face)),
            &mut NotificationStores {
                records: &mut notifications.records,
                attributes: &mut notifications.attributes,
                key_of: &result_key,
            },
        );
        assert!(matches!(
            result,
            Err(SolidError::InvalidInput {
                operation: "topology::brep::p7",
                ..
            })
        ));
        assert_eq!(temporary.infinite_region(), region);
        assert_eq!(temporary.regions().len(), 1);
        assert!(temporary.faces().is_empty());
    }

    #[test]
    fn region_void_uses_native_truthiness_and_validates_the_region_id() {
        let (mut brep, _) = one_face(false);
        let region = brep.infinite_region().unwrap();
        for (flag, expected) in [(0, false), (1, true), (2, true), (-1, true)] {
            brep.region_mut(region).unwrap().is_void = flag;
            assert_eq!(region_is_void(&brep, region), Ok(expected));
        }
        let missing = RegionId::from_index(99);
        assert!(matches!(
            region_is_void(&brep, missing),
            Err(SolidError::NotFound { entity: EntityRef::Region(id), .. }) if id == missing
        ));
    }

    #[test]
    fn faceuse_selection_returns_exact_extended_orientation_and_inset_use() {
        for flag in [0, 1, 2, -1] {
            for inset in [false, true] {
                // Break each direction separately: an inset after selecting the
                // first mate must dereference that mate, not the upward use again.
                for missing_first in [false, true] {
                    let (mut brep, face) = one_face(false);
                    let region = brep.infinite_region().unwrap();
                    brep.region_mut(region).unwrap().is_void = flag;
                    let first = brep.face(face).unwrap().faceuse.unwrap();
                    let second = brep.faceuse(first).unwrap().mate.unwrap();
                    let broken = if missing_first { first } else { second };
                    brep.faceuse_mut(broken).unwrap().mate = None;
                    let selected = select_offset_faceuse(&brep, face, true, inset, OP_EXTENDED);
                    let should_flip = flag == 0;
                    let needs_broken_mate = if missing_first {
                        should_flip || inset
                    } else {
                        should_flip && inset
                    };
                    if needs_broken_mate {
                        assert_status(selected, SM_ERR_NULL_POINTER);
                    } else {
                        assert_eq!(
                            selected,
                            Ok(if should_flip ^ inset { second } else { first })
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn faceuse_selection_returns_exact_rounded_identity_and_inset_use() {
        for flag in [0, 1, 2, -1] {
            for infinite_matches in [false, true] {
                for inset in [false, true] {
                    for missing_first in [false, true] {
                        let (mut brep, face) = one_face(false);
                        let region = brep.infinite_region().unwrap();
                        brep.region_mut(region).unwrap().is_void = flag;
                        if !infinite_matches {
                            let other = brep.add_region_record(Region::default()).unwrap();
                            brep.set_infinite_region(Some(other));
                        }
                        let first = brep.face(face).unwrap().faceuse.unwrap();
                        let second = brep.faceuse(first).unwrap().mate.unwrap();
                        let broken = if missing_first { first } else { second };
                        brep.faceuse_mut(broken).unwrap().mate = None;
                        let selected = select_offset_faceuse(&brep, face, false, inset, OP_SOLID);
                        let should_flip = !infinite_matches;
                        let needs_broken_mate = if missing_first {
                            should_flip || inset
                        } else {
                            should_flip && inset
                        };
                        if needs_broken_mate {
                            assert_status(selected, SM_ERR_NULL_POINTER);
                        } else {
                            assert_eq!(
                                selected,
                                Ok(if should_flip ^ inset { second } else { first })
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rounded_null_region_identity_is_not_an_extended_void_query() {
        let (mut brep, face) = one_face(false);
        let shell = brep.face(face).unwrap().shell;
        let first = brep.face(face).unwrap().faceuse.unwrap();
        brep.faceuse_mut(first).unwrap().mate = None;
        brep.set_infinite_region(None);
        // A non-null shell region differs from a null infinite region.
        assert_status(
            run_face_prefix(&mut executive(), &mut brep, face, false),
            SM_ERR_NULL_POINTER,
        );
        brep.shell_mut(shell).unwrap().region = None;
        assert!(matches!(
            run_face_prefix(&mut executive(), &mut brep, face, false),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_status(
            run_face_prefix(&mut executive(), &mut brep, face, true),
            SM_ERR_NULL_POINTER,
        );
    }

    #[test]
    fn offset_face_post_geometry_policy_matches_null_and_ssi_boundaries() {
        // Synthetic policy evidence; normal executive calls skip SSI generation.
        for merge in [false, true] {
            for extend in [false, true] {
                let mut executive = executive();
                executive.set_merge_results(merge);
                executive.set_extend_convex_edges(extend);
                for count in [0, 1, 5, 6] {
                    let rejected =
                        matches!((merge, extend, count), (true, _, 1 | 5 | 6) | (_, true, 6));
                    let result = executive.skip_offset_face_geometry(
                        FaceId::from_index(0),
                        true,
                        true,
                        count,
                    );
                    if rejected {
                        assert_status(result, SM_ERR);
                    } else {
                        assert_eq!(result, Ok(false));
                    }
                    assert_eq!(
                        executive.skip_offset_face_geometry(
                            FaceId::from_index(0),
                            false,
                            true,
                            count
                        ),
                        Ok(false)
                    );
                    assert_eq!(
                        executive.skip_offset_face_geometry(
                            FaceId::from_index(0),
                            false,
                            false,
                            count
                        ),
                        Ok(true)
                    );
                    assert_status(
                        executive.skip_offset_face_geometry(
                            FaceId::from_index(0),
                            true,
                            false,
                            count,
                        ),
                        SM_ERR,
                    );
                }
            }
        }
    }

    #[test]
    fn empty_edge_synchronization_is_a_no_op_not_a_geometry_dependency() {
        let mut original = source_brep();
        let start = original.add_vertex(Vec3::ZERO).unwrap();
        let end = original.add_vertex(Vec3::X).unwrap();
        let edge = original.add_edge(start, end).unwrap();
        let first = original
            .add_edgeuse_record(crate::topology::Edgeuse {
                edge: Some(edge),
                ..crate::topology::Edgeuse::default()
            })
            .unwrap();
        let second = original
            .add_edgeuse_record(crate::topology::Edgeuse {
                edge: Some(edge),
                ..crate::topology::Edgeuse::default()
            })
            .unwrap();
        let mut kernel = Kernel::default();
        for extended in [false, true] {
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            assert_eq!(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    exec.mapped_edge_prefix(
                        &mut kernel,
                        &mut original,
                        first,
                        second,
                        MarkType::Mark,
                        &BTreeSet::new(),
                        &mut notifications.context(),
                    )
                },
                Ok(())
            );
            assert!(exec.offset_brep().is_none());
            assert_eq!(kernel.context.current_mark(MarkType::Mark), 1);
            let missing = EdgeuseId::from_index(99);
            assert!(matches!(
                { let mut notifications = NotificationFixture::new(&original); exec.mapped_edge_prefix(&mut kernel, &mut original, first, missing, MarkType::Mark, &BTreeSet::new(), &mut notifications.context()) },
                Err(SolidError::NotFound { entity: EntityRef::Edgeuse(id), .. }) if id == missing
            ));
        }
    }

    #[test]
    fn static_snapshot_preserves_sign_absolute_distance_tolerance_and_flags() {
        let mut brep = source_brep();
        brep.set_tolerance(3.25e-7);
        for distance in [0.125, -0.125, 0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY] {
            for extend_convex_edges in [false, true] {
                for merge_results in [false, true] {
                    let options = OffsetOptions {
                        distance,
                        extend_convex_edges,
                        merge_results,
                    };
                    let exec = configured_executive(&brep, options);
                    assert_eq!(exec.operation(), OffsetOperation::SolidOffset);
                    assert_eq!(exec.offset_distance().to_bits(), distance.abs().to_bits());
                    assert_eq!(exec.inset(), distance < 0.0);
                    assert_eq!(exec.approximation_tol_3d(), brep.tolerance());
                    assert_eq!(exec.tangency_tol_degrees(), (2.0 * PI / 180.0) * 180.0 / PI);
                    assert_eq!(exec.extend_convex_edges(), extend_convex_edges);
                    assert_eq!(exec.merge_results(), merge_results);
                    assert!(!exec.create_offset_solid());
                    assert!(exec.shell_faces().is_empty());
                }
            }
        }
        let exec = configured_executive(
            &brep,
            OffsetOptions {
                distance: f64::NAN,
                ..OffsetOptions::default()
            },
        );
        assert!(exec.offset_distance().is_nan());
        assert!(!exec.inset());
    }

    #[test]
    fn shell_snapshot_keeps_all_flags_and_the_ordered_duplicate_face_list() {
        let mut original = source_brep();
        original.set_tolerance(6.5e-7);
        let faces = [
            FaceId::from_index(9),
            FaceId::from_index(3),
            FaceId::from_index(9),
        ];
        for extend_convex_edges in [false, true] {
            for merge_results in [false, true] {
                for create_offset_solid in [false, true] {
                    let options = ShellOptions {
                        offset: OffsetOptions {
                            distance: -0.25,
                            extend_convex_edges,
                            merge_results,
                        },
                        create_offset_solid,
                        merge_sheet_side_walls: false,
                    };
                    let exec = configured_shell_executive(&original, options, &faces);
                    assert_eq!(exec.operation(), OffsetOperation::SolidOffset);
                    assert_eq!(exec.offset_distance(), 0.25);
                    assert!(exec.inset());
                    assert_eq!(exec.approximation_tol_3d(), original.tolerance());
                    assert_eq!(exec.extend_convex_edges(), extend_convex_edges);
                    assert_eq!(exec.merge_results(), merge_results);
                    assert_eq!(exec.create_offset_solid(), create_offset_solid);
                    assert_eq!(exec.shell_faces(), &faces);
                }
            }
        }
    }

    #[test]
    fn shell_inner_ordinary_status_is_not_collapsed_like_static_offset() {
        let mut original = source_brep();
        let shell = original.add_shell().unwrap();
        original.add_face(shell).unwrap();
        let mut kernel = Kernel::default();
        // Exercise exactly the post-query shell helper: the real public shell
        // entry point must still defer at IsManifoldSolid before reaching it.
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&original);
                run_shell_offset(
                    &mut kernel,
                    &mut original,
                    // a thickness the input resolves, so the call reaches the shell helper
                    ShellOptions {
                        offset: OffsetOptions {
                            distance: 0.25,
                            ..OffsetOptions::default()
                        },
                        ..ShellOptions::default()
                    },
                    &[],
                    &mut notifications.context(),
                    OpenSplits::Joined,
                )
            },
            SM_ERR_NULL_POINTER,
        );
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&original);
                offset_brep(
                    &mut kernel,
                    &mut original,
                    // a distance the input resolves, so the call reaches the status collapse
                    OffsetOptions {
                        distance: 0.25,
                        ..OffsetOptions::default()
                    },
                    &mut notifications.context(),
                )
            },
            SM_ERR,
        );
        assert!(!kernel.context.doing_boolean());
    }

    #[test]
    fn defaults_are_false_and_the_direct_skip_default_is_false() {
        assert_eq!(OffsetOptions::default().distance, 0.0);
        assert!(!OffsetOptions::default().extend_convex_edges);
        assert!(!OffsetOptions::default().merge_results);
        assert!(!ShellOptions::default().create_offset_solid);
        assert!(!SolidOffsetOptions::default().skip_stitch_merge);
    }

    #[derive(Debug, Default)]
    struct NotificationLog(Vec<(NotifyOperation, ObjectRef, Option<ObjectRef>)>);

    impl crate::geom::context::NotifyCallback for NotificationLog {
        fn execute(
            &mut self,
            operation: NotifyOperation,
            caller: ObjectRef,
            data1: Option<ObjectRef>,
            _data2: Option<ObjectRef>,
            _data3: Option<ObjectRef>,
        ) -> Result<()> {
            self.0.push((operation, caller, data1));
            Ok(())
        }

        fn as_any(&self) -> Option<&dyn core::any::Any> {
            Some(self)
        }
    }

    #[test]
    fn face_geometry_error_precedes_builder_mutation_and_notifications() {
        let (mut original, face) = one_face(false);
        let mut fixture = NotificationFixture::new(&original);
        let mut executive = executive();
        executive
            .allocate_offset_brep(&Kernel::default(), &mut fixture.context())
            .unwrap();
        let original_before = format!("{original:?}");
        let result_before = format!("{:?}", executive.offset_brep());
        let records_before = fixture.records.clone();
        let attributes_before = format!("{:?}", fixture.attributes);
        let mut kernel = Kernel::default();
        kernel
            .context
            .set_user_notify_callback(Some(Box::<NotificationLog>::default()));
        kernel
            .context
            .set_sys_notify_callback(Some(Box::<NotificationLog>::default()));
        assert!(matches!(
            executive.offset_face_prefix(
                &mut kernel,
                &mut original,
                face,
                false,
                &mut fixture.context()
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(format!("{original:?}"), original_before);
        assert_eq!(format!("{:?}", executive.offset_brep()), result_before);
        assert_eq!(fixture.records, records_before);
        assert_eq!(format!("{:?}", fixture.attributes), attributes_before);
        for callback in [
            kernel.context.user_notify_callback(),
            kernel.context.sys_notify_callback(),
        ] {
            let log = callback
                .unwrap()
                .as_any()
                .unwrap()
                .downcast_ref::<NotificationLog>()
                .unwrap();
            assert!(log.0.is_empty());
        }
    }

    #[test]
    fn face_builder_kernel_scope_restores_callbacks_on_noop_and_early_error() {
        for has_surface in [false, true] {
            let (mut original, face) = one_face(true);
            let faceuse = original.face(face).unwrap().faceuse.unwrap();
            let mut fixture = NotificationFixture::new(&original);
            let source_key = original_key(EntityRef::Face(face));
            let offset_key = result_key(EntityRef::Face(face));
            assert_ne!(source_key.key, offset_key.key);
            fixture
                .records
                .get_mut(&source_key.key)
                .unwrap()
                .set_user_index1(17);
            fixture
                .records
                .or_default(offset_key.key)
                .set_user_index1(93);
            let records_before = fixture.records.clone();
            let mut kernel = Kernel::default();
            let event = (NotifyOperation::Copy, source_key, Some(offset_key));
            kernel
                .context
                .set_user_notify_callback(Some(Box::new(NotificationLog(vec![event]))));
            kernel
                .context
                .set_sys_notify_callback(Some(Box::new(NotificationLog(vec![event]))));
            let mut executive = executive();
            let mut surface =
                has_surface.then(|| Surface::from(Plane::from_normal(Vec3::Z, Vec3::Z)));
            // No temporary exists: a non-null surface reaches the builder's actual
            // NER before construction; null preserves its legacy successful no-op.
            let status = executive.build_offset_of_faceuse_with_kernel_context(
                &mut kernel,
                &mut original,
                faceuse,
                &mut surface,
                &crate::offset::offset_geometry_creation::SsiData::default(),
                &mut NotificationStores {
                    records: &mut fixture.records,
                    attributes: &mut fixture.attributes,
                    key_of: &original_key,
                },
                &result_key,
                &result_curve,
            );
            if has_surface {
                assert_status(status, SM_ERR_NULL_POINTER);
                assert!(surface.is_some());
            } else {
                assert_eq!(status, Ok(()));
            }
            assert_eq!(fixture.records, records_before);
            for callback in [
                kernel.context.user_notify_callback(),
                kernel.context.sys_notify_callback(),
            ] {
                let log = callback
                    .unwrap()
                    .as_any()
                    .unwrap()
                    .downcast_ref::<NotificationLog>()
                    .unwrap();
                assert_eq!(log.0, [event]);
            }
        }
    }

    fn wire_use(brep: &mut Brep) -> EdgeuseId {
        use crate::topology::{Edgeuse, EdgeuseOwner, Vertexuse, VertexuseOwner};
        let start = brep.add_vertex(Vec3::ZERO).unwrap();
        let end = brep.add_vertex(Vec3::X).unwrap();
        let edge = brep.add_edge(start, end).unwrap();
        brep.edge_mut(edge).unwrap().curve = Some(crate::curve::curve::Curve::from(
            crate::curve::line::Line::from_points(Vec3::ZERO, Vec3::X, 3),
        ));
        brep.edge_mut(edge).unwrap().interval = crate::geom::extent1d::Extent1d::from_raw(0.0, 1.0);
        let mut first = None;
        for (vertex, orientation) in [(start, OrientType::Same), (end, OrientType::Opposite)] {
            let vertexuse = brep
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(vertex),
                    ..Vertexuse::default()
                })
                .unwrap();
            let edgeuse = brep
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    vertexuse: Some(vertexuse),
                    owner: EdgeuseOwner::Shell(None),
                    orientation,
                    ..Edgeuse::default()
                })
                .unwrap();
            brep.vertexuse_mut(vertexuse).unwrap().owner = VertexuseOwner::Edgeuse(Some(edgeuse));
            brep.vertex_mut(vertex).unwrap().vertexuses.push(vertexuse);
            brep.edge_mut(edge).unwrap().edgeuses.push(edgeuse);
            first.get_or_insert(edgeuse);
        }
        first.unwrap()
    }

    #[test]
    fn mapped_builder_notifies_real_kernel_and_copies_disjoint_records_and_attributes() {
        use crate::geom::attribute::{Attribute, Behavior};
        let mut original = source_brep();
        let old = wire_use(&mut original);
        let mut result = Brep::new_with_infinite_region().unwrap();
        let result_brep = result_key(EntityRef::Brep(BrepId::from_index(0)));
        result.set_key(result_brep.key);
        let new = wire_use(&mut result);
        let mut fixture = NotificationFixture::new(&original);
        let entities = [
            (EntityRef::Edge(EdgeId::from_index(0)), 37),
            (EntityRef::Vertex(VertexId::from_index(0)), 11),
            (EntityRef::Vertex(VertexId::from_index(1)), 53),
        ];
        for (entity, value) in entities {
            fixture
                .records
                .get_mut(&original_key(entity).key)
                .unwrap()
                .set_user_index1(value);
            fixture
                .records
                .insert(result_key(entity).key, Topology::new());
        }
        let attribute = fixture
            .attributes
            .insert(Attribute::new(77, Behavior::Copy))
            .unwrap();
        fixture
            .attributes
            .add_attribute(original_key(entities[0].0).key, attribute)
            .unwrap();
        let mut kernel = Kernel::default();
        kernel
            .context
            .set_user_notify_callback(Some(Box::<NotificationLog>::default()));
        let mut outer =
            MarkLock::new(std::slice::from_mut(&mut kernel.context), 0, ALL_MARKS).unwrap();
        let mut exec = executive();
        exec.set_offset_brep(result);
        exec.relate_edgeuses(old, new);
        let status = with_mark_lock(&mut kernel, ALL_MARKS, |kernel, mark| {
            assert_eq!(mark, MarkType::Mark2);
            let current = kernel.context.current_mark(mark);
            let result = exec.mapped_edge_prefix(
                kernel,
                &mut original,
                old,
                old,
                mark,
                &BTreeSet::new(),
                &mut fixture.context(),
            );
            assert_eq!(kernel.context.current_mark(mark), current);
            assert!(kernel.context.is_mark_locked(mark));
            result
        })
        .unwrap();
        // EdgeuseOffset dereferences the wire use's null face (undefined upstream)
        // only after the edge and vertex notifications below.
        assert!(
            matches!(&status, Err(SolidError::InvalidInput { reason, .. }) if *reason == "edge use without face"),
            "{status:?}"
        );
        for (entity, value) in entities {
            assert_ne!(original_key(entity).key, result_key(entity).key);
            assert_eq!(
                fixture
                    .records
                    .get(&original_key(entity).key)
                    .unwrap()
                    .user_index1(),
                value
            );
            assert_eq!(
                fixture
                    .records
                    .get(&result_key(entity).key)
                    .unwrap()
                    .user_index1(),
                value
            );
        }
        assert!(fixture
            .attributes
            .find_attribute(result_key(entities[0].0).key, 77)
            .is_some());
        let log = kernel
            .context
            .user_notify_callback()
            .unwrap()
            .as_any()
            .unwrap()
            .downcast_ref::<NotificationLog>()
            .unwrap();
        let expected: Vec<_> = entities
            .into_iter()
            .map(|(entity, _)| {
                (
                    NotifyOperation::Copy,
                    original_key(entity),
                    Some(result_key(entity)),
                )
            })
            .collect();
        assert_eq!(log.0, expected);
        assert!(kernel.context.is_mark_locked(MarkType::Mark));
        assert!(!kernel.context.is_mark_locked(MarkType::Mark2));
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
        assert_eq!(kernel.context.current_mark(MarkType::Mark2), 3);
        outer
            .release(std::slice::from_mut(&mut kernel.context))
            .unwrap();
    }

    #[test]
    fn kernel_context_synchronization_preserves_result_keys_on_post_split_error() {
        let mut original = source_brep();
        let old = wire_use(&mut original);
        let other = wire_use(&mut original);
        let mut kernel = Kernel::default();
        let mut result = Brep::new_with_infinite_region().unwrap();
        result.set_key(result_key(EntityRef::Brep(BrepId::from_index(0))).key);
        result.set_editing_enabled(true);
        let whole = wire_use(&mut result);
        let part = wire_use(&mut result);
        let part_edge = eu::edge(&result, part).unwrap().unwrap();
        let part_interval = crate::geom::extent1d::Extent1d::from_raw(0.25, 1.0);
        result.edge_mut(part_edge).unwrap().interval = part_interval;
        result
            .edge_mut(part_edge)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .edit_parameterization(&kernel, &part_interval)
            .unwrap();
        let mut fixture = NotificationFixture::new(&original);
        let source_records = (*fixture.records).clone();
        let entities = result
            .edges()
            .iter()
            .map(|(id, _)| EntityRef::Edge(id))
            .chain(
                result
                    .edgeuses()
                    .iter()
                    .map(|(id, _)| EntityRef::Edgeuse(id)),
            )
            .chain(
                result
                    .vertices()
                    .iter()
                    .map(|(id, _)| EntityRef::Vertex(id)),
            )
            .chain(
                result
                    .vertexuses()
                    .iter()
                    .map(|(id, _)| EntityRef::Vertexuse(id)),
            )
            .chain(result.regions().iter().map(|(id, _)| EntityRef::Region(id)));
        for entity in entities {
            fixture
                .records
                .insert(result_key(entity).key, Topology::new());
        }
        kernel
            .context
            .set_user_notify_callback(Some(Box::<NotificationLog>::default()));
        let mut exec = executive();
        exec.set_offset_brep(result);
        exec.relate_edgeuses(old, part);
        exec.relate_edgeuses(other, whole);
        // This ownerless wire fixture splits, but has no cw/ccw neighbours for
        // insert_breaks to append. Preserve the real partial edit and callbacks
        // on the ensuing null-pointer status, not a fabricated synchronized list.
        assert_status(
            exec.synchronize_offset_edgeuses_with_kernel_context(
                &mut kernel,
                Some(old),
                Some(other),
                &mut NotificationStores {
                    records: &mut fixture.records,
                    attributes: &mut fixture.attributes,
                    key_of: &result_key,
                },
                &result_curve,
            ),
            1006,
        );
        assert_eq!(exec.offset_brep().unwrap().edges().len(), 3);
        assert_eq!(exec.offset_brep().unwrap().vertices().len(), 5);
        for (key, record) in source_records {
            assert_eq!(fixture.records.get(&key), Some(&record));
        }
        let whole_edge = eu::edge(exec.offset_brep().unwrap(), whole)
            .unwrap()
            .unwrap();
        let log = kernel
            .context
            .user_notify_callback()
            .unwrap()
            .as_any()
            .unwrap()
            .downcast_ref::<NotificationLog>()
            .unwrap();
        assert!(log.0.iter().any(
            |(operation, caller, _)| *operation == NotifyOperation::PreEdit
                && *caller == result_key(EntityRef::Edge(whole_edge))
        ));
        assert!(log
            .0
            .iter()
            .all(|(_, caller, _)| caller.key.0 >= 200_000_000_000));
        assert!(!kernel.context.doing_boolean());
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 1);
    }

    #[test]
    fn null_and_invalid_selection_guards_do_not_touch_notification_capability() {
        use crate::geom::attribute::{Attribute, Behavior};
        let (original, face) = one_face(true);
        let mut fixture = NotificationFixture::new(&original);
        let attribute = fixture
            .attributes
            .insert(Attribute::new(81, Behavior::Copy))
            .unwrap();
        fixture
            .attributes
            .add_attribute(original.key(), attribute)
            .unwrap();
        let before = fixture.records.clone();
        let never_key =
            |_: EntityRef| -> ObjectRef { panic!("guard called a topology key callback") };
        let never_curve =
            |_: EdgeId, _: i64| -> ObjectRef { panic!("guard called a curve key callback") };
        let mut kernel = Kernel::default();
        {
            let mut notifications = OffsetNotifications {
                records: &mut fixture.records,
                attributes: &mut fixture.attributes,
                original_key_of: &never_key,
                result_key_of: &never_key,
                original_curve_ref: &never_curve,
                result_curve_ref: &never_curve,
                boolean_source_lists: &|_, _| panic!("guard called a source-list callback"),
                result_brep: result_key(EntityRef::Brep(BrepId::from_index(0))),
                merge_identities: None,
            };
            assert_status(
                api_offset_brep_full(
                    &mut kernel,
                    None,
                    OffsetOptions::default(),
                    &mut notifications,
                ),
                1007,
            );
            assert_status(
                api_shell_brep_full(
                    &mut kernel,
                    None,
                    ShellOptions::default(),
                    &[None],
                    &COPY_IDS,
                    &mut notifications,
                ),
                1007,
            );
            for faces in [
                vec![None],
                vec![Some((BrepId::from_index(8), face))],
                vec![Some((BrepId::from_index(7), FaceId::from_index(99)))],
            ] {
                assert_status(
                    api_shell_brep_full(
                        &mut kernel,
                        Some(source(&original, 7)),
                        ShellOptions::default(),
                        &faces,
                        &COPY_IDS,
                        &mut notifications,
                    ),
                    1007,
                );
            }
            for extended in [false, true] {
                let mut exec = executive();
                exec.set_extend_convex_edges(extended);
                assert_status(
                    exec.do_solid_offset(
                        &mut kernel,
                        None,
                        SolidOffsetOptions::default(),
                        &mut notifications,
                    ),
                    SM_ERR_NULL_POINTER,
                );
                assert!(exec.offset_brep().is_none());
            }
            assert_status(
                executive().do_extended_offset(&mut kernel, None, &mut notifications),
                SM_ERR_NULL_POINTER,
            );
        }
        assert_eq!(fixture.records, before);
        assert_eq!(
            fixture.attributes.find_attribute(original.key(), 81),
            Some(attribute)
        );
        assert!(!kernel.context.doing_boolean());
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 1);
    }

    #[test]
    fn native_api_null_and_member_null_statuses_are_distinct() {
        let mut kernel = Kernel::default();
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&source_brep());
                api_offset_brep_full(
                    &mut kernel,
                    None,
                    OffsetOptions::default(),
                    &mut notifications.context(),
                )
            },
            1007,
        );
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&source_brep());
                api_shell_brep_full(
                    &mut kernel,
                    None,
                    ShellOptions::default(),
                    &[None],
                    &COPY_IDS,
                    &mut notifications.context(),
                )
            },
            1007,
        );
        for extended in [false, true] {
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            assert_status(
                {
                    let mut notifications = NotificationFixture::new(&source_brep());
                    exec.do_solid_offset(
                        &mut kernel,
                        None,
                        SolidOffsetOptions::default(),
                        &mut notifications.context(),
                    )
                },
                SM_ERR_NULL_POINTER,
            );
            assert!(exec.offset_brep().is_none());
            assert!(!kernel.context.doing_boolean());
        }
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&source_brep());
                executive().do_extended_offset(&mut kernel, None, &mut notifications.context())
            },
            SM_ERR_NULL_POINTER,
        );
    }

    #[test]
    fn extended_dispatch_ignores_skip_and_never_enters_boolean_scope() {
        let (mut original, _) = one_face(false);
        for previous in [false, true] {
            for skip_stitch_merge in [false, true] {
                let mut kernel = Kernel::default();
                kernel.context.set_doing_boolean(previous);
                let mut exec = executive();
                exec.set_extend_convex_edges(true);
                assert!(matches!(
                    {
                        let mut notifications = NotificationFixture::new(&original);
                        exec.do_solid_offset(
                            &mut kernel,
                            Some(&mut original),
                            SolidOffsetOptions { skip_stitch_merge },
                            &mut notifications.context(),
                        )
                    },
                    Err(SolidError::InvalidInput { .. })
                ));
                assert_eq!(kernel.context.doing_boolean(), previous);
                assert_eq!(exec.offset_brep().unwrap().tolerance(), 1.0e-6);
            }
        }
    }

    #[test]
    fn boolean_scope_restores_on_success_ordinary_error_and_deferred_error() {
        for previous in [false, true] {
            let mut kernel = Kernel::default();
            kernel.context.set_doing_boolean(previous);
            assert_eq!(
                with_doing_boolean(&mut kernel, |kernel| {
                    assert!(kernel.context.doing_boolean());
                    Ok(37)
                }),
                Ok(37)
            );
            assert_eq!(kernel.context.doing_boolean(), previous);
            for error in [
                SolidError::sm_err(OP_SOLID),
                SolidError::unported("SmBrep::ShrinkGeometry", "topology.brep_p4"),
            ] {
                let result: Result<()> = with_doing_boolean(&mut kernel, |kernel| {
                    assert!(kernel.context.doing_boolean());
                    Err(error.clone())
                });
                assert_eq!(result, Err(error));
                assert_eq!(kernel.context.doing_boolean(), previous);
            }
        }
    }

    #[test]
    fn rounded_face_offset_uses_real_infinite_region_before_geometry_creation() {
        let (mut original, _) = one_face(false);
        let mut kernel = Kernel::default();
        for inset in [false, true] {
            let mut exec = executive();
            exec.set_inset(inset);
            assert!(matches!(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    exec.do_solid_offset(
                        &mut kernel,
                        Some(&mut original),
                        SolidOffsetOptions::default(),
                        &mut notifications.context(),
                    )
                },
                Err(SolidError::InvalidInput { .. })
            ));
            assert!(!kernel.context.doing_boolean());
            assert!(exec.offset_brep().unwrap().faces().is_empty());
        }
    }

    #[test]
    fn faces_are_processed_in_native_order_without_grouping_selected_faces_first() {
        let (mut original, first) = one_face(false);
        let shell = original.face(first).unwrap().shell;
        let second = original.add_face(shell).unwrap();
        let mut kernel = Kernel::default();
        for extended in [false, true] {
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            exec.set_shell_faces(&[second]);
            assert!(matches!(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    exec.do_solid_offset(
                        &mut kernel,
                        Some(&mut original),
                        SolidOffsetOptions::default(),
                        &mut notifications.context(),
                    )
                },
                Err(SolidError::InvalidInput { .. })
            ));
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            exec.set_shell_faces(&[first]);
            // The first face's copy prefix reaches its missing surface before
            // even inspecting the malformed second face's absent faceuse.
            assert_status(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    exec.do_solid_offset(
                        &mut kernel,
                        Some(&mut original),
                        SolidOffsetOptions::default(),
                        &mut notifications.context(),
                    )
                },
                SM_ERR_NULL_POINTER,
            );
        }
    }

    #[test]
    fn empty_solid_always_shrinks_before_skip_or_merge() {
        let mut original = source_brep();
        for previous in [false, true] {
            for skip_stitch_merge in [false, true] {
                for merge in [false, true] {
                    let mut kernel = Kernel::default();
                    kernel.context.set_doing_boolean(previous);
                    let mut exec = executive();
                    exec.set_merge_results(merge);
                    exec.set_create_offset_solid(true);
                    let result = {
                        let mut notifications = NotificationFixture::new(&original);
                        exec.do_solid_offset(
                            &mut kernel,
                            Some(&mut original),
                            SolidOffsetOptions { skip_stitch_merge },
                            &mut notifications.context(),
                        )
                    };
                    assert_eq!(kernel.context.doing_boolean(), previous);
                    if skip_stitch_merge {
                        // The shrunk empty temporary is handed over unstitched.
                        let result = result.unwrap();
                        assert!(result.faces().is_empty());
                        assert_eq!(result.tolerance(), exec.approximation_tol_3d());
                        assert!(exec.offset_brep().is_none());
                    } else if merge {
                        // the empty offset merges into the new merge B-rep, which
                        // takes the original's tolerance; the temporary is deleted
                        let result = result.unwrap();
                        assert!(result.faces().is_empty());
                        assert_eq!(result.tolerance(), original.tolerance());
                        assert!(exec.offset_brep().is_none());
                    } else {
                        assert!(result.unwrap().faces().is_empty());
                        assert!(exec.offset_brep().is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn copied_face_requests_real_curves_and_surface_before_p7_constructor() {
        let mut kernel = Kernel::default();
        for extended in [false, true] {
            let (mut original, face) = one_face(false);
            let mut exec = executive();
            exec.set_shell_faces(&[face, face]);
            exec.set_extend_convex_edges(extended);
            assert_status(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    exec.do_solid_offset(
                        &mut kernel,
                        Some(&mut original),
                        SolidOffsetOptions::default(),
                        &mut notifications.context(),
                    )
                },
                SM_ERR_NULL_POINTER,
            );
            assert_eq!(exec.shell_faces(), &[face, face]);
            assert!(!kernel.context.doing_boolean());
        }
        for extended in [false, true] {
            let (mut original, face) = one_face(true);
            let mut exec = executive();
            exec.set_shell_faces(&[face]);
            exec.set_extend_convex_edges(extended);
            // The loop-free fixture reaches p7's real input guard. The temporary
            // supplies its actual infinite region, not p7's stale None fallback.
            let mut notifications = NotificationFixture::new(&original);
            let error = exec
                .do_solid_offset(
                    &mut kernel,
                    Some(&mut original),
                    SolidOffsetOptions::default(),
                    &mut notifications.context(),
                )
                .unwrap_err();
            assert!(matches!(
                error,
                SolidError::InvalidInput {
                    operation: "topology::brep::p7",
                    ..
                }
            ));
            assert!(exec.offset_brep().unwrap().faces().is_empty());
        }
    }

    #[test]
    fn extension_reaches_real_replace_surface_with_result_identity_and_live_callback() {
        let mut kernel = Kernel::default();
        kernel
            .context
            .set_user_notify_callback(Some(Box::<NotificationLog>::default()));
        let (mut result, face) = one_face(true);
        let face_ref = result_key(EntityRef::Face(face));
        result.set_key(result_key(EntityRef::Brep(BrepId::from_index(0))).key);
        let old_domain = result.face(face).unwrap().uv_domain;
        result.face_mut(face).unwrap().rectangular_trim = 1;
        let mut fixture = NotificationFixture::new(&source_brep());
        let mut record = Topology::new();
        record.set_user_index1(912);
        fixture.records.insert(face_ref.key, record);
        let mut exec = executive();
        exec.insert_extended_surface(
            face_ref.key.0,
            Surface::from(Plane::from_normal(Vec3::Z, Vec3::Z)),
        );
        exec.set_offset_brep(result);
        assert_eq!(
            exec.extend_result_faces_prefix(&mut kernel, MarkType::Mark, &mut fixture.context()),
            Ok(())
        );
        // ReplaceSurface ran in full: PRE_EDIT, SetSurface's CHANGE_GEOMETRY (with the
        // surfaces' identities) and POST_EDIT, then the extended surface replaced the
        // face's surface and its trim domain was chosen
        let result = exec.offset_brep().unwrap();
        assert_eq!(result.faces().len(), 1);
        assert_eq!(
            result.face(face).unwrap().rectangular_trim,
            crate::topology::face::p2::UNSURE
        );
        assert_ne!(result.face(face).unwrap().uv_domain, old_domain);
        let record_after = fixture.records.get(&face_ref.key).unwrap();
        assert_eq!(record_after.user_index1(), 912);
        assert!(record_after.is_marked(&kernel.context, MarkType::Mark));
        let log = kernel
            .context
            .user_notify_callback()
            .unwrap()
            .as_any()
            .unwrap()
            .downcast_ref::<NotificationLog>()
            .unwrap();
        // two ReplaceSurface calls, each PRE_EDIT, CHANGE_GEOMETRY (the new plane's
        // identity as data 1) and POST_EDIT on the face
        let ops: Vec<_> = log.0.iter().map(|(op, caller, _)| (*op, *caller)).collect();
        let round = [
            (NotifyOperation::PreEdit, face_ref),
            (NotifyOperation::ChangeGeometry, face_ref),
            (NotifyOperation::PostEdit, face_ref),
        ];
        assert_eq!(ops, [round, round].concat());
        for (op, _, data1) in &log.0 {
            if *op == NotifyOperation::ChangeGeometry {
                assert_eq!(data1.map(|d| d.type_code), Some(15011));
            } else {
                assert_eq!(*data1, Some(face_ref));
            }
        }
    }

    #[test]
    fn extended_faces_skip_marked_before_geometry_or_notification() {
        let mut kernel = Kernel::default();
        kernel
            .context
            .set_user_notify_callback(Some(Box::<NotificationLog>::default()));
        let (result, face_id) = one_face(true);
        let original_trim = result.face(face_id).unwrap().rectangular_trim;
        let key = result_key(EntityRef::Face(face_id));
        let mut fixture = NotificationFixture::new(&source_brep());
        let mut record = Topology::new();
        record.set_user_index1(321);
        record.mark(Some(&kernel.context), MarkType::Mark);
        fixture.records.insert(key.key, record);
        let original_records = fixture.records.clone();
        let mut exec = executive();
        exec.insert_extended_surface(
            key.key.0,
            Surface::from(Plane::from_normal(Vec3::Z, Vec3::Z)),
        );
        exec.set_offset_brep(result);
        assert_eq!(
            exec.extend_result_faces_prefix(&mut kernel, MarkType::Mark, &mut fixture.context()),
            Ok(())
        );
        let result = exec.offset_brep().unwrap();
        assert_eq!(
            result.face(face_id).unwrap().rectangular_trim,
            original_trim
        );
        assert_eq!(fixture.records, original_records);
        assert_eq!(fixture.records.get(&key.key).unwrap().user_index1(), 321);
        let log = kernel
            .context
            .user_notify_callback()
            .unwrap()
            .as_any()
            .unwrap()
            .downcast_ref::<NotificationLog>()
            .unwrap();
        assert!(log.0.is_empty());
    }

    /// #27064: in a local operation, an offset face whose sources all keep their surfaces and
    /// every edge and vertex (a wall of an earlier thread beside the moved face) already lies
    /// on its own surface within its own trims. `extend_result_faces_prefix` leaves it as it
    /// is: no extended surface swapped in and back, its trims not dropped. A face that is not
    /// kept is still extended: one with no kept source, one with only one of two sources
    /// kept, and an inverted one.
    #[test]
    fn kept_faces_are_not_extended_again() {
        let source_fu = FaceuseId::from_index(0);
        let other_fu = FaceuseId::from_index(1);
        // the face's `rectangular_trim` and `uv_domain` after the step, with its record's
        // notifications, for an executive `setup` relates to it
        let run = |setup: &dyn Fn(&mut OffsetExecutive, FaceId)| {
            let mut kernel = Kernel::default();
            kernel
                .context
                .set_user_notify_callback(Some(Box::<NotificationLog>::default()));
            let (mut result, face_id) = one_face(true);
            let key = result_key(EntityRef::Face(face_id));
            result.set_key(result_key(EntityRef::Brep(BrepId::from_index(0))).key);
            result.face_mut(face_id).unwrap().rectangular_trim = 1;
            let original_domain = result.face(face_id).unwrap().uv_domain;
            let mut fixture = NotificationFixture::new(&source_brep());
            let mut exec = OffsetExecutive::new(OffsetOperation::LocalOperation, 0.0, 1.0e-6);
            setup(&mut exec, face_id);
            exec.insert_extended_surface(
                key.key.0,
                Surface::from(Plane::from_normal(Vec3::Z, Vec3::Z)),
            );
            exec.set_offset_brep(result);
            assert_eq!(
                exec.extend_result_faces_prefix(
                    &mut kernel,
                    MarkType::Mark,
                    &mut fixture.context()
                ),
                Ok(())
            );
            let face = exec.offset_brep().unwrap().face(face_id).unwrap();
            let notified = !kernel
                .context
                .user_notify_callback()
                .unwrap()
                .as_any()
                .unwrap()
                .downcast_ref::<NotificationLog>()
                .unwrap()
                .0
                .is_empty();
            (
                face.rectangular_trim,
                face.uv_domain == original_domain,
                notified,
            )
        };

        let kept = |exec: &mut OffsetExecutive, face: FaceId| {
            exec.relate_faceuse(source_fu, face);
            exec.kept_faceuses.insert(source_fu);
        };
        assert_eq!(run(&kept), (1, true, false));

        let unsure = crate::topology::face::p2::UNSURE;
        let not_kept = |exec: &mut OffsetExecutive, face: FaceId| {
            exec.relate_faceuse(source_fu, face);
        };
        assert_eq!(run(&not_kept).0, unsure);
        let half_kept = |exec: &mut OffsetExecutive, face: FaceId| {
            kept(exec, face);
            exec.relate_faceuse(other_fu, face);
        };
        assert_eq!(run(&half_kept).0, unsure);
        let inverted = |exec: &mut OffsetExecutive, face: FaceId| {
            kept(exec, face);
            exec.inverted_faces.insert(face);
        };
        assert_eq!(run(&inverted).0, unsure);
    }

    #[test]
    fn extended_face_is_marked_before_real_replace_surface() {
        let mut kernel = Kernel::default();
        let (result, face_id) = one_face(true);
        let key = result_key(EntityRef::Face(face_id));
        let mut fixture = NotificationFixture::new(&source_brep());
        let mut record = Topology::new();
        record.set_user_index1(654);
        fixture.records.insert(key.key, record);
        let mut exec = executive();
        exec.insert_extended_surface(
            key.key.0,
            Surface::from(Plane::from_normal(Vec3::Z, Vec3::Z)),
        );
        exec.set_offset_brep(result);
        assert_eq!(
            exec.extend_result_faces_prefix(&mut kernel, MarkType::Mark, &mut fixture.context()),
            Ok(())
        );
        let record = fixture.records.get(&key.key).unwrap();
        assert_eq!(record.user_index1(), 654);
        assert!(record.is_marked(&kernel.context, MarkType::Mark));
    }

    #[test]
    fn trim_domain_failure_is_generic_sm_err() {
        let original = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let extension = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let outside = Extent2d::from_bounds(-2.0, -2.0, 3.0, 3.0);
        assert_status(
            choose_extended_domain(
                &outside,
                &original,
                &extension,
                crate::math::EFF_ZERO,
                || Ok(()),
            ),
            SM_ERR,
        );
    }

    #[test]
    fn empty_extended_uses_p1_stitch_choice_and_releases_its_mark_on_error() {
        let mut original = source_brep();
        for create_solid in [false, true] {
            for previous in [false, true] {
                let mut kernel = Kernel::default();
                kernel.context.set_doing_boolean(previous);
                let mut exec = executive();
                exec.set_create_offset_solid(create_solid);
                assert_reaches_merge({
                    let mut notifications = NotificationFixture::new(&original);
                    exec.do_extended_offset(
                        &mut kernel,
                        Some(&mut original),
                        &mut notifications.context(),
                    )
                });
                assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
                assert!(!kernel.context.is_mark_locked(MarkType::Mark));
                assert_eq!(kernel.context.doing_boolean(), previous);
            }
        }
    }

    #[test]
    fn extended_scope_preserves_an_outer_mark_lock_and_releases_its_own() {
        let mut original = source_brep();
        let mut kernel = Kernel::default();
        let mut outer =
            MarkLock::new(std::slice::from_mut(&mut kernel.context), 0, ALL_MARKS).unwrap();
        assert_eq!(outer.mark_type(), MarkType::Mark);
        assert_reaches_merge({
            let mut notifications = NotificationFixture::new(&original);
            executive().do_extended_offset(
                &mut kernel,
                Some(&mut original),
                &mut notifications.context(),
            )
        });
        assert!(kernel.context.is_mark_locked(MarkType::Mark));
        assert!(!kernel.context.is_mark_locked(MarkType::Mark2));
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
        assert_eq!(kernel.context.current_mark(MarkType::Mark2), 3);
        outer
            .release(std::slice::from_mut(&mut kernel.context))
            .unwrap();
    }

    #[test]
    fn stale_mapped_edgeuse_is_not_silently_skipped_on_the_empty_extended_path() {
        let mut original = source_brep();
        for extended in [false, true] {
            let mut kernel = Kernel::default();
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            let missing = EdgeuseId::from_index(9);
            exec.relate_edgeuses(missing, EdgeuseId::from_index(4));
            let result = {
                let mut notifications = NotificationFixture::new(&original);
                exec.do_extended_offset(
                    &mut kernel,
                    Some(&mut original),
                    &mut notifications.context(),
                )
            };
            assert!(matches!(
                result,
                Err(SolidError::NotFound { entity: EntityRef::Edgeuse(id), .. })
                    if id == missing
            ));
            assert!(exec.offset_brep().is_some());
            assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
            assert!(!kernel.context.is_mark_locked(MarkType::Mark));
        }
    }

    #[test]
    fn empty_extended_merge_reaches_remove_faces_even_without_candidate_faces() {
        let mut original = source_brep();
        let mut kernel = Kernel::default();
        let mut exec = executive();
        exec.set_merge_results(true);
        let result = {
            let mut notifications = NotificationFixture::new(&original);
            exec.do_extended_offset(
                &mut kernel,
                Some(&mut original),
                &mut notifications.context(),
            )
        };
        // the empty offset merges into an empty result
        assert!(result.unwrap().faces().is_empty());
        // RemoveFaces ran in RemoveExcessFaces on the merged result (cpp:1772),
        // releasing its nested mark; the pass before the piecewise merge is gone
        // (WR-341), so the counter is two below upstream's 5.
        assert_eq!(kernel.context.current_mark(MarkType::Mark2), 3);
        assert!(!kernel.context.is_mark_locked(MarkType::Mark2));
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
        assert!(!kernel.context.is_mark_locked(MarkType::Mark));
    }

    #[test]
    fn nonempty_shell_list_skips_remove_faces_but_not_piecewise_merge_shrink() {
        let mut original = source_brep();
        let mut kernel = Kernel::default();
        let mut exec = executive();
        exec.set_merge_results(true);
        exec.set_shell_faces(&[FaceId::from_index(0)]);
        let result = {
            let mut notifications = NotificationFixture::new(&original);
            exec.do_extended_offset(
                &mut kernel,
                Some(&mut original),
                &mut notifications.context(),
            )
        };
        assert!(result.unwrap().faces().is_empty());
        assert!(!kernel.context.is_mark_locked(MarkType::Mark));
    }

    #[test]
    fn static_offset_collapses_only_ordinary_statuses() {
        for error in [
            SolidError::null_pointer(OP_SOLID),
            SolidError::invalid_input(OP_SOLID, "bad topology"),
            SolidError::Upstream {
                operation: OP_SOLID,
                code: 1023,
                entity: None,
            },
        ] {
            assert_status(collapse_offset_status::<()>(Err(error)), SM_ERR);
        }
        assert_eq!(collapse_offset_status(Ok(17)), Ok(17));
        assert_dependency(
            collapse_offset_status::<()>(Err(SolidError::unported(
                "SmBrep::ShrinkGeometry",
                "topology.brep_p4",
            ))),
            "SmBrep::ShrinkGeometry",
            "topology.brep_p4",
        );

        let mut original = source_brep();
        let shell = original.add_shell().unwrap();
        original.add_face(shell).unwrap(); // native invalid/dereferenced faceuse
        let mut kernel = Kernel::default();
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&original);
                offset_brep(
                    &mut kernel,
                    &mut original,
                    // a distance the input resolves, so the call reaches the status collapse
                    OffsetOptions {
                        distance: 0.25,
                        ..OffsetOptions::default()
                    },
                    &mut notifications.context(),
                )
            },
            SM_ERR,
        );
        assert!(!kernel.context.doing_boolean());
    }

    #[test]
    fn static_and_api_offset_flags_select_the_real_empty_extended_path() {
        let mut original = source_brep();
        for extended in [false, true] {
            let mut kernel = Kernel::default();
            let options = OffsetOptions {
                distance: -0.25,
                extend_convex_edges: extended,
                merge_results: false,
            };
            let result = {
                let mut notifications = NotificationFixture::new(&original);
                api_offset_brep_full(
                    &mut kernel,
                    Some(&mut original),
                    options,
                    &mut notifications.context(),
                )
            };
            if extended {
                assert_reaches_merge(result);
            } else {
                // The rounded empty offset now completes.
                assert!(result.unwrap().faces().is_empty());
            }
            assert!(!kernel.context.doing_boolean());
        }
    }

    #[test]
    fn shell_boolean_continuation_uses_the_production_dependency_not_self_deferral() {
        for distance in [-0.25, 0.25, -0.0, 0.0] {
            let original = source_brep();
            let key = original.key();
            let mut fixture = NotificationFixture::new(&original);
            let mut input = Some(original);
            let mut kernel = Kernel::default();
            let mut shell = Brep::new();
            shell.set_key(result_key(EntityRef::Brep(BrepId::from_index(0))).key);
            let mut lock = MarkLock::new(std::slice::from_mut(&mut kernel.context), 0, 1).unwrap();
            let mark = lock.mark_type();
            let before = kernel.context.current_mark(mark);
            assert_reaches_merge(shell_difference(
                &mut kernel,
                &mut input,
                shell,
                distance,
                1.0e-6,
                &mut fixture.context(),
            ));
            // (an inset keeps the original as the primary operand; an outset's original is
            // the other operand, which a late engine error may already have consumed)
            if distance < 0.0 {
                assert_eq!(input.as_ref().unwrap().key(), key);
            }
            assert!(fixture.records.contains_key(&key));
            assert!(kernel.context.is_mark_locked(mark));
            assert_eq!(kernel.context.current_mark(mark), before);
            lock.release(std::slice::from_mut(&mut kernel.context))
                .unwrap();
        }
    }

    #[test]
    fn latent_shell_auto_tolerance_reaches_the_real_bounding_box_dependency() {
        for distance in [-0.25, 0.25, -0.0, 0.0] {
            let original = source_brep();
            let original_key_value = original.key();
            let mut fixture = NotificationFixture::new(&original);
            let mut input = Some(original);
            let mut kernel = Kernel::default();
            let result = shell_difference(
                &mut kernel,
                &mut input,
                Brep::new(),
                distance,
                crate::math::EFF_ZERO * 0.5,
                &mut fixture.context(),
            );
            // ManifoldBoolean resets DoingBoolean only on success: its SER exits leave it
            // set (SmMerge.cpp:2551, 3114, 4148)
            assert_eq!(kernel.context.doing_boolean(), result.is_err());
            assert_reaches_merge(result);
            if distance < 0.0 {
                assert_eq!(input.as_ref().unwrap().key(), original_key_value);
            }
            assert!(fixture.records.contains_key(&original_key_value));
        }
    }

    #[test]
    fn latent_shell_boolean_orders_operands_and_reports_real_consumption_on_every_exit() {
        use crate::boolean::merge::p4::{ManifoldIntersector, MergeEntity};
        for distance in [-0.25, 0.25, -0.0, 0.0] {
            for exit in [0, 1, 2] {
                // success, early error, post-consumption error
                let original = source_brep();
                let original_key_value = original.key();
                let mut fixture = NotificationFixture::new(&original);
                let mut input = Some(original);
                let mut shell = Brep::new();
                let shell_key = result_key(EntityRef::Brep(BrepId::from_index(0))).key;
                shell.set_key(shell_key);
                let mut kernel = Kernel::default();
                kernel.context.set_doing_boolean(true);
                let mut lock =
                    MarkLock::new(std::slice::from_mut(&mut kernel.context), 0, 1).unwrap();
                let mark = lock.mark_type();
                let before = kernel.context.current_mark(mark);
                let result = shell_difference_with(
                    &mut kernel,
                    &mut input,
                    shell,
                    distance,
                    3.125e-7,
                    &mut fixture.context(),
                    |adapter, kernels, primary, other, _| {
                        let inset = distance < 0.0;
                        assert_eq!(
                            primary.as_ref().unwrap().key(),
                            if inset { original_key_value } else { shell_key }
                        );
                        assert_eq!(
                            other.as_ref().unwrap().key(),
                            if inset { shell_key } else { original_key_value }
                        );
                        let vertex = EntityRef::Vertex(VertexId::from_index(0));
                        assert_eq!(
                            adapter.object_key(false, MergeEntity::Vertex(VertexId::from_index(0))),
                            (if inset { original_key } else { result_key })(vertex).key
                        );
                        assert_eq!(
                            adapter.intersection_tolerances(),
                            (3.125e-7, 20.0 * PI / 180.0)
                        );
                        assert_eq!(
                            adapter.merge.options,
                            crate::boolean::merge::p1::MergeOptions::default()
                        );
                        assert!(kernels.other.is_none());
                        assert!(kernels.primary.context.doing_boolean());
                        assert!(kernels.primary.context.is_mark_locked(mark));
                        assert_eq!(kernels.primary.context.current_mark(mark), before);
                        if exit == 1 {
                            return Err(SolidError::sm_err("test::early"));
                        }
                        *other = None;
                        if exit == 2 {
                            return Err(SolidError::unported(
                                "SmBrep::DeleteStaleCaches",
                                "topology.brep_p2",
                            ));
                        }
                        Ok(true)
                    },
                );
                if exit == 0 {
                    assert_eq!(
                        result.unwrap().key(),
                        if distance < 0.0 {
                            original_key_value
                        } else {
                            shell_key
                        }
                    );
                    assert!(input.is_none());
                } else {
                    assert!(result.is_err());
                    assert_eq!(input.is_some(), exit == 1 || distance < 0.0);
                }
                assert!(fixture.records.contains_key(&original_key_value));
                assert!(fixture.records.contains_key(&shell_key));
                assert!(kernel.context.doing_boolean());
                assert!(kernel.context.is_mark_locked(mark));
                lock.release(std::slice::from_mut(&mut kernel.context))
                    .unwrap();
            }
        }
    }

    #[test]
    fn latent_shell_boolean_routes_region_attributes_and_real_callbacks_after_operand_swap() {
        use crate::boolean::merge::p4::{ManifoldIntersector, MergeEntity};
        use crate::geom::attribute::{ids, Attribute, Behavior};
        for distance in [-0.25, 0.25, -0.0, 0.0] {
            let mut original = source_brep();
            let region = original
                .add_region_record(Region {
                    in_brep: true,
                    ..Region::default()
                })
                .unwrap();
            original.region_mut(region).unwrap().set_is_void(0);
            let mut shell = Brep::new();
            shell.set_key(result_key(EntityRef::Brep(BrepId::from_index(0))).key);
            assert_eq!(
                shell
                    .add_region_record(Region {
                        in_brep: true,
                        ..Region::default()
                    })
                    .unwrap(),
                region
            );
            shell.region_mut(region).unwrap().set_is_void(0);
            let mut fixture = NotificationFixture::new(&original);
            fixture
                .records
                .insert(result_key(EntityRef::Region(region)).key, Topology::new());
            let inset = distance < 0.0;
            let primary_key =
                (if inset { original_key } else { result_key })(EntityRef::Region(region)).key;
            let other_key =
                (if inset { result_key } else { original_key })(EntityRef::Region(region)).key;
            let merge = fixture
                .attributes
                .insert(Attribute::merge_region(primary_key, 0, other_key, 0))
                .unwrap();
            fixture
                .attributes
                .add_attribute(primary_key, merge)
                .unwrap();
            let color = fixture
                .attributes
                .insert(Attribute::color(81, Vec3::Y, Behavior::Copy))
                .unwrap();
            fixture
                .attributes
                .add_attribute(primary_key, color)
                .unwrap();
            let mut kernel = Kernel::default();
            kernel
                .context
                .set_user_notify_callback(Some(Box::new(NotificationLog::default())));
            let mut input = Some(original);
            assert_status(
                shell_difference_with(
                    &mut kernel,
                    &mut input,
                    shell,
                    distance,
                    1.0e-6,
                    &mut fixture.context(),
                    |adapter, kernels, primary, other, attributes| {
                        assert_eq!(
                            adapter.object_key(false, MergeEntity::Region(region)),
                            primary_key
                        );
                        adapter.propagate_regions(
                            kernels,
                            primary.as_ref().unwrap(),
                            other.as_ref().unwrap(),
                            attributes,
                            BooleanOperation::Difference,
                        )?;
                        Err(SolidError::sm_err("test::after-notify"))
                    },
                ),
                SM_ERR,
            );
            let log = kernel
                .context
                .user_notify_callback()
                .unwrap()
                .as_any()
                .unwrap()
                .downcast_ref::<NotificationLog>()
                .unwrap();
            let notice = log
                .0
                .iter()
                .find(|notice| notice.0 == NotifyOperation::RegPropagation)
                .unwrap();
            assert_eq!(notice.1.key, primary_key);
            assert_eq!(notice.2, Some(boolean_source_lists(!inset, region)[0]));
            assert!(fixture
                .attributes
                .find_attribute(primary_key, ids::OTHER_REGION_ID)
                .is_none());
            assert!(fixture.attributes.find_attribute(primary_key, 81).is_some());
            assert!(fixture.records.contains_key(&other_key));
            assert!(input.is_some());
        }
    }

    #[test]
    fn shell_manifold_query_precedes_strict_distance_guard_and_retains_input() {
        for distance in [0.0, -0.0, 1.0e-30, -1.0e-30, 0.25, -0.25] {
            let mut original = source_brep();
            original.set_tolerance(1.0e-5);
            let mut kernel = Kernel::default();
            let outcome = {
                let mut notifications = NotificationFixture::new(&original);
                OffsetExecutive::shell_brep(
                    &mut kernel,
                    original,
                    ShellOptions {
                        offset: OffsetOptions {
                            distance,
                            extend_convex_edges: true,
                            merge_results: true,
                        },
                        create_offset_solid: true,
                        merge_sheet_side_walls: false,
                    },
                    &[],
                    &mut notifications.context(),
                )
            };
            if distance.abs() < 2.0e-5 {
                assert!(!outcome.input_ownership_transferred());
                assert_status(outcome.result, 1007);
                assert_eq!(kernel.context.current_mark(MarkType::Mark), 1);
                let retained = outcome.retained_input.as_ref().unwrap();
                assert_eq!(retained.tolerance(), 1.0e-5);
                assert_eq!(retained.key(), source_brep().key());
                assert!(retained.faces().is_empty());
                assert!(retained.edges().is_empty());
                assert!(retained.vertices().is_empty());
                assert!(retained.regions().is_empty());
            } else {
                // the empty offset merges; a solid shell of a non-manifold input
                // merges the (empty) input in, consuming it, and stitches
                assert!(outcome.input_ownership_transferred());
                let shell = outcome.result.unwrap();
                assert!(shell.faces().is_empty());
                assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
            }
            assert!(!kernel.context.is_mark_locked(MarkType::Mark));
            assert!(!kernel.context.doing_boolean());
        }
    }

    #[test]
    fn shell_distance_boundary_is_strict_without_extra_finite_checks() {
        let tolerance: f64 = 0.125;
        let boundary = 2.0 * tolerance;
        assert_status(check_shell_radius(0.0, tolerance), 1007);
        assert_status(check_shell_radius(-0.0, tolerance), 1007);
        assert_status(
            check_shell_radius(f64::from_bits(boundary.to_bits() - 1), tolerance),
            1007,
        );
        assert_eq!(check_shell_radius(boundary, tolerance), Ok(()));
        assert_eq!(
            check_shell_radius(f64::from_bits(boundary.to_bits() + 1), tolerance),
            Ok(())
        );
        assert_eq!(check_shell_radius(f64::INFINITY, tolerance), Ok(()));
        assert_eq!(check_shell_radius(f64::NAN, tolerance), Ok(()));
        assert_eq!(check_shell_radius(0.0, 0.0), Ok(()));
        assert_eq!(check_shell_radius(0.0, -1.0), Ok(()));
    }

    #[test]
    fn shell_api_rejects_null_foreign_and_out_of_range_selection_before_copy() {
        let (original, face) = one_face(true);
        let mut kernel = Kernel::default();
        let good = Some((BrepId::from_index(7), face));
        for faces in [
            vec![None],
            vec![good, None],
            vec![Some((BrepId::from_index(8), face))],
            vec![good, Some((BrepId::from_index(8), face))],
            vec![Some((BrepId::from_index(7), FaceId::from_index(99)))],
        ] {
            assert_status(
                {
                    let mut notifications = NotificationFixture::new(&original);
                    api_shell_brep_full(
                        &mut kernel,
                        Some(source(&original, 7)),
                        ShellOptions::default(),
                        &faces,
                        &COPY_IDS,
                        &mut notifications.context(),
                    )
                },
                1007,
            );
        }
        assert!(original.face(face).unwrap().surface.is_some());
        assert_eq!(original.faces().len(), 1);
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 1);
    }

    #[test]
    fn foreign_face_zero_cannot_alias_source_face_zero() {
        let (original, original_face) = one_face(true);
        let (foreign, foreign_face) = one_face(true);
        assert_eq!(original_face, foreign_face);
        assert_eq!(original_face.index(), 0);
        let mut kernel = Kernel::default();
        assert_status(
            {
                let mut notifications = NotificationFixture::new(&original);
                api_shell_brep_full(
                    &mut kernel,
                    Some(source(&original, 7)),
                    ShellOptions::default(),
                    &[Some((source(&foreign, 8).handle, foreign_face))],
                    &COPY_IDS,
                    &mut notifications.context(),
                )
            },
            1007,
        );
        assert_copied(&{
            let mut notifications = NotificationFixture::new(&original);
            api_shell_brep_full(
                &mut kernel,
                Some(source(&original, 7)),
                ShellOptions::default(),
                &[Some((BrepId::from_index(7), original_face))],
                &COPY_IDS,
                &mut notifications.context(),
            )
        });
    }

    #[test]
    fn api_validates_every_selection_and_keeps_duplicates_before_actual_copy() {
        let (original, face) = one_face(true);
        let good = Some((BrepId::from_index(3), face));
        assert_eq!(
            validate_shell_faces(source(&original, 3), &[good, good]),
            Ok(())
        );
        let mut kernel = Kernel::default();
        for distance in [0.0, -0.0, -0.5, 0.5] {
            assert_copied(&{
                let mut notifications = NotificationFixture::new(&original);
                api_shell_brep_full(
                    &mut kernel,
                    Some(source(&original, 3)),
                    ShellOptions {
                        offset: OffsetOptions {
                            distance,
                            extend_convex_edges: true,
                            merge_results: true,
                        },
                        create_offset_solid: true,
                        merge_sheet_side_walls: false,
                    },
                    &[good, good],
                    &COPY_IDS,
                    &mut notifications.context(),
                )
            });
        }
        // An empty list still copies; it does not jump to IsManifoldSolid or the
        // shell distance check. No source arena or geometry is changed.
        assert_copied(&{
            let mut notifications = NotificationFixture::new(&original);
            api_shell_brep_full(
                &mut kernel,
                Some(source(&original, 3)),
                ShellOptions::default(),
                &[],
                &COPY_IDS,
                &mut notifications.context(),
            )
        });
        assert_eq!(original.faces().len(), 1);
        assert_eq!(
            original.face(face).unwrap().uv_domain,
            Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0)
        );
    }

    #[test]
    fn malformed_face_error_restores_context_and_retains_allocated_temporary() {
        let mut original = source_brep();
        let shell = original.add_shell().unwrap();
        let face = original.add_face(shell).unwrap();
        original.face_mut(face).unwrap().faceuse = Some(FaceuseId::from_index(99));
        for previous in [false, true] {
            let mut kernel = Kernel::default();
            kernel.context.set_doing_boolean(previous);
            let mut exec = executive();
            let result = {
                let mut notifications = NotificationFixture::new(&original);
                exec.do_solid_offset(
                    &mut kernel,
                    Some(&mut original),
                    SolidOffsetOptions::default(),
                    &mut notifications.context(),
                )
            };
            assert!(matches!(
                result,
                Err(SolidError::NotFound {
                    entity: EntityRef::Faceuse(id),
                    ..
                }) if id == FaceuseId::from_index(99)
            ));
            assert_eq!(kernel.context.doing_boolean(), previous);
            assert_eq!(exec.offset_brep().unwrap().tolerance(), 1.0e-6);
        }
    }

    /// A sheet of two squares side by side, stitched along their shared edge (`x = 10`).
    fn two_square_sheet(k: &mut Kernel) -> Brep {
        use crate::primitive::api_primitives::create_plane;
        let mut sheet = create_plane(k, Vec3::new(0.0, 0.0, 0.0), 10.0, 10.0).unwrap();
        let other = create_plane(k, Vec3::new(10.0, 0.0, 0.0), 10.0, 10.0).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &result_key,
        };
        bp3::merge_brep(k, &mut env, &mut sheet, &other, &copy_key, None, None, true).unwrap();
        crate::topology::brep::p4::stitch_faces(k, &mut sheet, 1.0e-5, None, false).unwrap();
        sheet.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
        sheet
    }

    /// tangency-labs/solidcore#978: thickening a sheet makes one side wall per lamina
    /// edge, so where two consecutive boundary edges lie on one line their walls are two
    /// faces on one plane. With the opt-in they come back as one face: two squares side
    /// by side thickened 1 give 8 faces (2 sheet, 2 offset, 4 walls) instead of 10; the
    /// sheet's own split stays.
    #[test]
    fn issue_978_thickened_sheet_coplanar_walls_are_one_face() {
        let thicken = |merge: bool| -> Brep {
            let mut kernel = Kernel::default();
            let sheet = two_square_sheet(&mut kernel);
            assert_eq!(sheet.face_list().len(), 2);
            let mut notifications = NotificationFixture::new(&sheet);
            let outcome = OffsetExecutive::shell_brep(
                &mut kernel,
                sheet,
                ShellOptions {
                    offset: OffsetOptions {
                        distance: 1.0,
                        extend_convex_edges: true,
                        merge_results: true,
                    },
                    create_offset_solid: true,
                    merge_sheet_side_walls: merge,
                },
                &[],
                &mut notifications.context(),
            );
            outcome.result.unwrap()
        };
        let plain = thicken(false);
        let merged = thicken(true);
        assert_eq!(plain.face_list().len(), 10);
        assert_eq!(merged.face_list().len(), 8);
        // no planar wall is left on a non-plane surface after the merge
        let planes = merged
            .face_list()
            .iter()
            .filter(|&&f| {
                merged
                    .face(f)
                    .unwrap()
                    .surface
                    .as_ref()
                    .is_some_and(|s| s.is_kind_of(Plane::TYPE).unwrap())
            })
            .count();
        assert!(planes >= 4, "{planes}");
    }

    /// A 30 x 20 x 6 plate with an r = 1.5 through hole whose wall is 1 from the front
    /// side (y = 0): shelled 1.5 inward, the hole's offset crosses the front's.
    fn plate_with_hole_near_side(k: &mut Kernel) -> Brep {
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        let plate = create_box(k, Vec3::new(0.0, 0.0, 0.0), 30.0, 20.0, 6.0).unwrap();
        let hole = create_cylinder(k, Vec3::new(15.0, 2.5, -1.0), 1.5, 8.0).unwrap();
        let mut part = crate::boolean::api_brep::boolean_difference(k, plate, hole).unwrap();
        part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
        part
    }

    /// tangency-labs/solidcore#977: for a closed shell (no open face) `RemoveExcessFaces`
    /// ran before the merge, while the offset faces were untrimmed, and took faces that
    /// bound the offset (each with an edge inside the excess); the merged offset then
    /// enclosed no region. The excess is now found after the merge only, and the closed
    /// shell of a plate whose hole offset crosses a side is a solid. (The hole's offset
    /// crosses the side's, so the run also resolves the offset faces' crossing loops,
    /// #854, as the fork did before this fix.)
    #[test]
    fn issue_977_closed_shell_excess_faces_after_merge() {
        let shell = || -> Result<Brep> {
            let mut kernel = Kernel::default();
            let part = plate_with_hole_near_side(&mut kernel);
            let mut notifications = NotificationFixture::new(&part);
            OffsetExecutive::shell_brep(
                &mut kernel,
                part,
                ShellOptions {
                    offset: OffsetOptions {
                        distance: -1.5,
                        extend_convex_edges: true,
                        merge_results: true,
                    },
                    create_offset_solid: false,
                    merge_sheet_side_walls: false,
                },
                &[],
                &mut notifications.context(),
            )
            .result
        };
        let fixed = shell().unwrap();
        assert!(brep_is_manifold_solid(&fixed).unwrap());
    }

    /// A frustum (r 20 at z = 0 to r 30 at z = 60, drafted about 9.46 degrees) built as
    /// the union of two half cones, so its side is two faces, and its top face(s).
    fn two_half_frustum(k: &mut Kernel) -> (Brep, Vec<FaceId>) {
        use crate::primitive::api_primitives::create_partial_cone;
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let a = create_partial_cone(k, origin, 20.0, 30.0, 60.0, 0.0, 180.0).unwrap();
        let b = create_partial_cone(k, origin, 20.0, 30.0, 60.0, 180.0, 360.0).unwrap();
        let mut part = crate::boolean::api_brep::boolean_union(k, a, b).unwrap();
        part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
        let top = planar_faces_at_z(k, &part, 60.0);
        (part, top)
    }

    /// The plane faces of `part` lying at height `z`.
    fn planar_faces_at_z(k: &Kernel, part: &Brep, z: f64) -> Vec<FaceId> {
        part.face_list()
            .iter()
            .copied()
            .filter(|&f| {
                let face = part.face(f).unwrap();
                let s = face.surface.as_ref().unwrap();
                s.is_kind_of(Plane::TYPE).unwrap()
                    && (s.evaluate_point(k, face.uv_domain.mid()).unwrap().z - z).abs() < 1e-6
            })
            .collect()
    }

    /// tangency-labs/solidcore#469: with extended convex edges each edge's two offset
    /// faces are mated along it (`EdgeuseOffset`), but `PiecewiseMerge`'s `sNoSSI` lists
    /// only cap-face and tangent pairs, so the merge intersects them again; on a frustum
    /// built as two half faces, shelled 2 inward open at the top, the plane/offset-cone
    /// curve stops short of the inner seam and splits the rim. The mated pairs are related
    /// too: 7 faces, 12 edges and 8 vertices.
    #[test]
    fn issue_469_extended_offset_mated_edges_not_intersected_again() {
        let mut kernel = Kernel::default();
        let (part, top) = two_half_frustum(&mut kernel);
        assert!(!top.is_empty());
        let mut notifications = NotificationFixture::new(&part);
        let shell = OffsetExecutive::shell_brep(
            &mut kernel,
            part,
            ShellOptions {
                offset: OffsetOptions {
                    distance: -2.0,
                    extend_convex_edges: true,
                    merge_results: true,
                },
                create_offset_solid: false,
                merge_sheet_side_walls: false,
            },
            &top,
            &mut notifications.context(),
        )
        .result
        .unwrap();
        assert!(brep_is_manifold_solid(&shell).unwrap());
        assert_eq!(
            (
                shell.face_list().len(),
                shell.edge_list().len(),
                shell.vertex_list().len()
            ),
            (7, 12, 8)
        );
    }

    /// tangency-labs/solidcore#403 (WR-463): a sphere r10 cut by a box to a hemisphere has
    /// a rim of two arcs (270 and 90 degrees) of one circle. Shelled 2 inward open at the
    /// flat face, the offset of that circle is trimmed to the interval between two points
    /// for both arcs, so the flat face gets the long arc twice and the cavity is no solid.
    /// Each arc takes the part of the circle it runs along: a solid of volume
    /// 2/3 pi (10^3 - 8^3).
    #[test]
    fn issue_403_hemisphere_rim_arcs_keep_their_own_trim() {
        use crate::primitive::api_primitives::{create_box, create_sphere};
        let shell = || -> Result<(bool, f64)> {
            let mut kernel = Kernel::default();
            let ball = create_sphere(&mut kernel, Vec3::new(0.0, 0.0, 0.0), 10.0).unwrap();
            let upper =
                create_box(&mut kernel, Vec3::new(-20.0, -20.0, 0.0), 40.0, 40.0, 20.0).unwrap();
            let mut part =
                crate::boolean::api_brep::boolean_intersection(&mut kernel, ball, upper).unwrap();
            part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
            let flat = planar_faces_at_z(&kernel, &part, 0.0);
            assert_eq!(flat.len(), 1);
            let mut notifications = NotificationFixture::new(&part);
            OffsetExecutive::shell_brep(
                &mut kernel,
                part,
                ShellOptions {
                    offset: OffsetOptions {
                        distance: -2.0,
                        extend_convex_edges: true,
                        merge_results: true,
                    },
                    create_offset_solid: false,
                    merge_sheet_side_walls: false,
                },
                &flat,
                &mut notifications.context(),
            )
            .result
            .map(|mut shell| {
                let store = AttributeStore::default();
                let key_of = |_| ObjectKey(0);
                let attributes = crate::mass::integrator::properties::PropertyAttributes {
                    store: &store,
                    key_of: &key_of,
                };
                let volume = crate::mass::integrator::properties::brep_volume(
                    &kernel,
                    &mut shell,
                    1e-6,
                    &attributes,
                )
                .unwrap();
                (brep_is_manifold_solid(&shell).unwrap(), volume)
            })
        };
        let (solid, volume) = shell().unwrap();
        let expected = 2.0 / 3.0 * PI * (1000.0 - 512.0);
        assert!(
            solid && (volume - expected).abs() < 1e-6 * expected,
            "{volume}"
        );
    }

    /// A 40 x 40 x 10 plate with a 4 mm through hole at (4.5, 20), 0.5 from the side
    /// x = 0, and its top face.
    fn plate_with_hole_by_side(k: &mut Kernel) -> (Brep, Vec<FaceId>) {
        use crate::primitive::api_primitives::{create_box, create_cylinder};
        let plate = create_box(k, Vec3::new(0.0, 0.0, 0.0), 40.0, 40.0, 10.0).unwrap();
        let hole = create_cylinder(k, Vec3::new(4.5, 20.0, -1.0), 2.0, 12.0).unwrap();
        let mut part = crate::boolean::api_brep::boolean_difference(k, plate, hole).unwrap();
        part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
        let top = planar_faces_at_z(k, &part, 10.0);
        (part, top)
    }

    /// tangency-labs/solidcore#854: an offset face's loops are each trimmed only where
    /// their own edges meet, so shelling this plate 1.5 inward open at the top grows
    /// the hole's offset (r 3.5) past the offset side x = 1.5, and the offset floor's
    /// loops cross; the merge cannot use it. With the opt-in the floor is rebuilt from
    /// the stretches of its loops that bound it, and the shell is a solid of the closed
    /// form's volume (the fork's C++ gives 4554.583397 against 4554.583419).
    #[test]
    fn issue_854_offset_face_crossing_loops_resolved() {
        let mut kernel = Kernel::default();
        let (part, top) = plate_with_hole_by_side(&mut kernel);
        assert_eq!(top.len(), 1);
        let mut notifications = NotificationFixture::new(&part);
        let mut shell = OffsetExecutive::shell_brep(
            &mut kernel,
            part,
            ShellOptions {
                offset: OffsetOptions {
                    distance: -1.5,
                    extend_convex_edges: true,
                    merge_results: true,
                },
                create_offset_solid: false,
                merge_sheet_side_walls: false,
            },
            &top,
            &mut notifications.context(),
        )
        .result
        .unwrap();
        assert!(brep_is_manifold_solid(&shell).unwrap());
        let store = AttributeStore::default();
        let key_of = |_| ObjectKey(0);
        let attributes = crate::mass::integrator::properties::PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        let volume = crate::mass::integrator::properties::brep_volume(
            &kernel,
            &mut shell,
            1e-6,
            &attributes,
        )
        .unwrap();
        assert!(
            (volume - 4554.583419).abs() < 1e-6 * 4554.583419,
            "volume {volume}"
        );
    }

    

    

    /// Adds to `b` the six faces of the box `lo..hi`, each a separate face of the infinite
    /// region over its side's rectangle, its top face raised by `top_gap` above the side
    /// faces' top edges.
    fn add_loose_box_faces(k: &mut Kernel, b: &mut Brep, lo: Vec3, hi: Vec3, top_gap: f64) {
        use crate::math::Point2;
        use crate::topology::brep::p8::{create_face_from_surface, FaceBuildEnv};
        use crate::topology::topology_traverser::Marks;
        // (origin, x axis, y axis, u range, v range) of each side's plane
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let top = hi.z + top_gap;
        let sides = [
            (Vec3::new(0.0, 0.0, lo.z), y, x, (lo.y, hi.y), (lo.x, hi.x)),
            (Vec3::new(0.0, 0.0, top), x, y, (lo.x, hi.x), (lo.y, hi.y)),
            (Vec3::new(0.0, lo.y, 0.0), x, z, (lo.x, hi.x), (lo.z, hi.z)),
            (Vec3::new(0.0, hi.y, 0.0), z, x, (lo.z, hi.z), (lo.x, hi.x)),
            (Vec3::new(lo.x, 0.0, 0.0), z, y, (lo.z, hi.z), (lo.y, hi.y)),
            (Vec3::new(hi.x, 0.0, 0.0), y, z, (lo.y, hi.y), (lo.z, hi.z)),
        ];
        for (origin, u_axis, v_axis, (u0, u1), (v0, v1)) in sides {
            let domain = Extent2d::from_bounds(u0, v0, u1, v1);
            let surface = Surface::from(Plane::new(
                origin,
                u_axis,
                v_axis,
                Point2::new(1.0, 1.0),
                &domain,
            ));
            let mut state = crate::topology::brep::p2::ArenaNotifyState::new(b);
            let mut env = state.env(None);
            let mut marks = Marks::default();
            let this_face = |face| {
                crate::topology::brep_cache::arena_identity(
                    crate::topology::brep_cache::CacheObject::Face(face),
                )
            };
            let mut fenv = FaceBuildEnv {
                env: &mut env,
                marks: &mut marks,
                this_face: &this_face,
            };
            create_face_from_surface(k, b, Some(surface), &domain, &mut fenv).unwrap();
        }
    }

    /// WR-455: a merged offset whose one pass at the body's tolerance closes a small box
    /// while the main box stays open across a gap (its top raised 3 times the tolerance
    /// above its walls) that only widening closes. Kept with the one pass alone,
    /// `MakeManifold` would leave the small box only (volume 1); the widened stitch closes
    /// both, and `MakeManifold` keeps both: 10 x 10 x (10 + gap) + 1. As a sheet's offset
    /// (not to be a solid) nothing is widened and the main box stays open.
    #[test]
    fn merged_offset_widens_when_only_widening_closes_the_body() {
        let build = |k: &mut Kernel| {
            let mut b = crate::topology::brep::p3::new_brep(
                k,
                crate::geom::tol::USE_DEFAULT,
                crate::geom::tol::USE_DEFAULT,
            )
            .unwrap();
            let gap = 3.0 * b.tolerance();
            add_loose_box_faces(
                k,
                &mut b,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 10.0, 10.0),
                gap,
            );
            add_loose_box_faces(
                k,
                &mut b,
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(21.0, 1.0, 1.0),
                0.0,
            );
            b.use_arena_naming().unwrap();
            (b, gap)
        };
        let mut k = Kernel::default();
        let (mut b, gap) = build(&mut k);
        stitch_merged_offset(&mut k, &mut b, true).unwrap();
        crate::topology::brep::p5::make_manifold(&mut k, &mut b, None, false).unwrap();
        assert!(brep_is_manifold_solid(&b).unwrap());
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 12);
        let store = AttributeStore::default();
        let key_of = |_| ObjectKey(0);
        let attributes = crate::mass::integrator::properties::PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        let volume =
            crate::mass::integrator::properties::brep_volume(&k, &mut b, 1e-9, &attributes)
                .unwrap();
        let expected = 100.0 * (10.0 + gap) + 1.0;
        assert!(
            (volume - expected).abs() <= 1e-9 * expected,
            "volume {volume} want {expected}"
        );

        // as a sheet's offset: the one pass only, so the main box stays open
        let mut k = Kernel::default();
        let (mut b, _) = build(&mut k);
        stitch_merged_offset(&mut k, &mut b, false).unwrap();
        assert!(!brep_is_closed_manifold(&b).unwrap());
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 12);
    }

    /// WR-346: an r 1, h 4 cylinder's extended inset by 1 or 1.5 collapses its side wall
    /// (offset radius `1 - d` is 0 or negative), and with nothing beside it to mate across
    /// the offset is refused as [`OffsetFailure::Collapses`], naming the wall, the distance
    /// and the wall's radius 1, the inset that still builds being under it. (Not an empty
    /// success: the inset set is empty here, but a collapsed face left unbridged does not
    /// prove the whole offset empty in general, only that this face cannot be built.)
    #[test]
    fn wr346_unbridged_collapsed_wall_is_refused_as_collapses() {
        use crate::error::Reason;
        for d in [1.0, 1.5] {
            let mut kernel = Kernel::default();
            let mut part = crate::primitive::api_primitives::create_cylinder(
                &mut kernel,
                Vec3::new(0.0, 0.0, 0.0),
                1.0,
                4.0,
            )
            .unwrap();
            part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
            let wall: Vec<FaceId> = part
                .face_list()
                .iter()
                .copied()
                .filter(|&f| {
                    !part
                        .face(f)
                        .unwrap()
                        .surface
                        .as_ref()
                        .unwrap()
                        .is_kind_of(Plane::TYPE)
                        .unwrap()
                })
                .collect();
            assert_eq!(wall.len(), 1, "the side wall");
            let mut notifications = NotificationFixture::new(&part);
            let mut exec = OffsetExecutive::new(OffsetOperation::SolidOffset, d, 1e-6);
            exec.set_inset(true);
            exec.set_extend_convex_edges(true);
            exec.set_merge_results(false);
            let e = exec
                .do_solid_offset(
                    &mut kernel,
                    Some(&mut part),
                    SolidOffsetOptions::default(),
                    &mut notifications.context(),
                )
                .unwrap_err();
            let Some(Reason::Offset(OffsetFailure::Collapses {
                face,
                distance,
                radius,
            })) = e.failure().map(|f| &f.reason)
            else {
                panic!("d {d}: not a collapse: {e}");
            };
            assert_eq!(*face, wall[0], "d {d}");
            assert_eq!(*distance, d, "d {d}: the distance as asked");
            assert!((radius - 1.0).abs() <= 1e-9, "d {d}: radius {radius}");
            assert_eq!(e.sm_status(), Some(SM_ERR), "d {d}");
        }
    }

    /// tangency-labs/solidcore#855: a 40 x 40 x 10 plate with a 4 mm hole at (4.99, 20)
    /// shelled 1.5 inward open at the top: the hole's offset (r 3.5) crosses the offset
    /// side x = 1.5 only 0.01 mm deep. Upstream's `StitchIntoSolid` doubles its tolerance
    /// until the cut-off rims of that crossing are welded, and the shell is no solid.
    /// The kernel's stitch at the body's tolerance (WR-455) leaves a solid whose volume is
    /// the inner box less the hole's offset disk (cut by x = 1.5), over the height 8.5,
    /// valid at every `check_brep` level; the tangential contact found at a curve's end (the
    /// other fix of #855, WR-455) is always on and does not change this shell.
    /// The one pass closes the inner region here but leaves the rims open, so this is the
    /// trial's refusal: widened, the stitch makes upstream's weld and the shell is refused
    /// with 1001 (as with the widening run unconditionally).
    #[test]
    fn issue_855_offset_stitch_keeps_the_bodys_tolerance() {
        let shell = || -> Result<Option<f64>> {
            use crate::primitive::api_primitives::{create_box, create_cylinder};
            let mut kernel = Kernel::default();
            let plate =
                create_box(&mut kernel, Vec3::new(0.0, 0.0, 0.0), 40.0, 40.0, 10.0).unwrap();
            let hole =
                create_cylinder(&mut kernel, Vec3::new(4.99, 20.0, -1.0), 2.0, 12.0).unwrap();
            let mut part =
                crate::boolean::api_brep::boolean_difference(&mut kernel, plate, hole).unwrap();
            part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
            let top = planar_faces_at_z(&kernel, &part, 10.0);
            let mut notifications = NotificationFixture::new(&part);
            let mut result = OffsetExecutive::shell_brep(
                &mut kernel,
                part,
                ShellOptions {
                    offset: OffsetOptions {
                        distance: -1.5,
                        extend_convex_edges: true,
                        merge_results: true,
                    },
                    create_offset_solid: false,
                    merge_sheet_side_walls: false,
                },
                &top,
                &mut notifications.context(),
            )
            .result?;
            if !brep_is_manifold_solid(&result)? {
                return Ok(None);
            }
            for level in [CheckLevel::Level0, CheckLevel::Level1, CheckLevel::Level2] {
                let checked = check_brep(&mut kernel, &mut result, level)?;
                assert!(checked.is_valid(), "{level:?}: {:?}", checked.lines());
            }
            let store = AttributeStore::default();
            let key_of = |_| ObjectKey(0);
            let attributes = crate::mass::integrator::properties::PropertyAttributes {
                store: &store,
                key_of: &key_of,
            };
            let volume = crate::mass::integrator::properties::brep_volume(
                &kernel,
                &mut result,
                1e-6,
                &attributes,
            )?;
            Ok(Some(volume))
        };
        // the closed form 40 x 40 x 10 less the hole, less the cavity: 8.5 high over the
        // inner box (37 x 37) less the hole's offset disk (r 3.5, centre 3.49 from x = 1.5)
        // cut by x = 1.5
        let expected = 4564.924657;
        let volume = shell().unwrap().unwrap();
        assert!(
            (volume - expected).abs() < 1e-6 * expected,
            "volume {volume}"
        );
    }

    /// tangency-labs/solidcore#380: a closed inward shell of a box whose wall is as thick
    /// as (or thicker than) the inradius leaves no cavity. WR-454's typed empty-cavity
    /// refusal (1007) takes precedence over the shell's no-closed-solid guard (1001); a
    /// thinner wall still shells.
    #[test]
    fn issue_380_shell_with_no_cavity_fails_with_the_fix() {
        let shell = |wall: f64| -> Result<Brep> {
            use crate::primitive::api_primitives::create_box;
            let mut kernel = Kernel::default();
            let mut part =
                create_box(&mut kernel, Vec3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
            part.set_key(original_key(EntityRef::Brep(BrepId::from_index(0))).key);
            let mut notifications = NotificationFixture::new(&part);
            OffsetExecutive::shell_brep(
                &mut kernel,
                part,
                ShellOptions {
                    offset: OffsetOptions {
                        distance: -wall,
                        extend_convex_edges: true,
                        merge_results: true,
                    },
                    create_offset_solid: false,
                    merge_sheet_side_walls: false,
                },
                &[],
                &mut notifications.context(),
            )
            .result
        };
        for wall in [5.0, 6.0] {
            // WR-454's typed refusal (1007), named: the inset collapses the whole body
            let e = shell(wall).unwrap_err();
            assert_eq!(e.sm_status(), Some(1007));
            assert_eq!(
                e.offset_failure(),
                Some(&OffsetFailure::ShellLeavesNoCavity { distance: -wall }),
                "{e}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::OffsetCollapses, "{e}");
        }
        let thin = shell(1.0).unwrap();
        assert!(brep_is_manifold_solid(&thin).unwrap());
    }

    /// TE-O-18 part 5 (#19851): what the offset and the shell refuse of their input, and
    /// the extended offset's refusals, are named offset causes that keep the status upstream
    /// returned (`solidcore/docs/failure-codes-and-reproduction.md` §6, rules 1, 7 and 9).
    #[test]
    fn the_inputs_and_refusals_of_p2_are_named_causes_with_their_statuses() {
        use crate::error::{ErrorKind, SM_ERR_INVALID_INPUT};
        let named = |e: SolidError, cause: OffsetFailure, kind: ErrorKind, status: i32| {
            assert_eq!(e.offset_failure(), Some(&cause), "{e}");
            assert_eq!(e.kind(), kind, "{e}");
            assert_eq!(e.sm_status(), Some(status), "{e}");
            assert!(!e.is_defect(), "{e}");
        };
        // a shell wall below twice the body's tolerance
        named(
            check_shell_radius(0.1, 0.125).unwrap_err(),
            OffsetFailure::ShellWallUnresolved {
                wall: 0.1,
                smallest: 0.25,
            },
            ErrorKind::InvalidInput,
            SM_ERR_INVALID_INPUT,
        );
        // no B-rep given: native 1007 at the API, 1006 at the executive
        let mut kernel = Kernel::default();
        let original = source_brep();
        let mut fixture = NotificationFixture::new(&original);
        named(
            api_offset_brep_full(
                &mut kernel,
                None,
                OffsetOptions::default(),
                &mut fixture.context(),
            )
            .unwrap_err(),
            OffsetFailure::BrepNotGiven,
            ErrorKind::InvalidInput,
            SM_ERR_INVALID_INPUT,
        );
        named(
            api_shell_brep_full(
                &mut kernel,
                None,
                ShellOptions::default(),
                &[],
                &COPY_IDS,
                &mut fixture.context(),
            )
            .unwrap_err(),
            OffsetFailure::BrepNotGiven,
            ErrorKind::InvalidInput,
            SM_ERR_INVALID_INPUT,
        );
        // a face of the input with no surface, copied as a shell face
        let (mut bare, bare_face) = one_face(false);
        for extended in [false, true] {
            let mut exec = executive();
            exec.set_extend_convex_edges(extended);
            exec.set_shell_faces(&[bare_face]);
            let mut notifications = NotificationFixture::new(&bare);
            let e = exec
                .do_solid_offset(
                    &mut kernel,
                    Some(&mut bare),
                    SolidOffsetOptions::default(),
                    &mut notifications.context(),
                )
                .unwrap_err();
            named(
                e,
                OffsetFailure::FaceHasNoSurface { face: bare_face },
                ErrorKind::InvalidInput,
                SM_ERR_NULL_POINTER,
            );
        }
        named(
            executive()
                .do_solid_offset(
                    &mut kernel,
                    None,
                    SolidOffsetOptions::default(),
                    &mut fixture.context(),
                )
                .unwrap_err(),
            OffsetFailure::BrepNotGiven,
            ErrorKind::InvalidInput,
            SM_ERR_NULL_POINTER,
        );
        named(
            executive()
                .do_extended_offset(&mut kernel, None, &mut fixture.context())
                .unwrap_err(),
            OffsetFailure::BrepNotGiven,
            ErrorKind::InvalidInput,
            SM_ERR_NULL_POINTER,
        );
        // a face selection that is empty or names no face of the shell's body
        let (brep, face) = one_face(true);
        let good = Some((BrepId::from_index(3), face));
        for selection in [None, Some((BrepId::from_index(4), face))] {
            named(
                validate_shell_faces(source(&brep, 3), &[good, selection]).unwrap_err(),
                OffsetFailure::ShellFaceNotOfBody { index: 1 },
                ErrorKind::InvalidInput,
                SM_ERR_INVALID_INPUT,
            );
        }
        // an extended offset's face whose offset surface collapses; one whose offset surface
        // meets itself is a defect, as the offset skips that search
        for (merge, extend, curves) in [(true, false, 1), (false, true, 6)] {
            let mut exec = executive();
            exec.set_merge_results(merge);
            exec.set_extend_convex_edges(extend);
            named(
                exec.skip_offset_face_geometry(face, true, false, 0)
                    .unwrap_err(),
                OffsetFailure::ExtendedFaceCollapses {
                    face,
                    distance: exec.offset_distance(),
                },
                ErrorKind::OffsetCollapses,
                SM_ERR,
            );
            let e = exec
                .skip_offset_face_geometry(face, true, true, curves)
                .unwrap_err();
            assert!(e.is_defect(), "{e}");
            assert_eq!(e.sm_status(), Some(SM_ERR), "{e}");
            assert!(e.to_string().contains("skips the self-intersection"), "{e}");
        }
        // an offset face's trim past both its surface's domain and the extension's
        let inside = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let extension = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        let outside = Extent2d::from_bounds(-2.0, -2.0, 3.0, 3.0);
        named(
            choose_extended_domain(&outside, &inside, &extension, crate::math::EFF_ZERO, || {
                Ok(())
            })
            .unwrap_err(),
            OffsetFailure::TrimPastExtension,
            ErrorKind::Unsupported,
            SM_ERR,
        );
    }

    /// TE-O-18 part 5 (#19851): a link of the input's B-rep, or the executive's own offset
    /// B-rep, that is not there is a defect that says which, with the status of upstream's
    /// `NER` (the conversion guide, rule 2).
    #[test]
    fn a_missing_offset_brep_is_a_defect_and_a_missing_input_link_is_named() {
        let defect = |e: SolidError, says: &str| {
            assert!(e.is_defect(), "{e}");
            assert!(
                matches!(e.offset_failure(), Some(OffsetFailure::Defect { .. })),
                "{e}"
            );
            assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER), "{e}");
            assert!(e.to_string().contains(says), "{e}");
        };
        // a step run before the offset B-rep is allocated
        let mut kernel = Kernel::default();
        let (brep, face) = one_face(true);
        let mut fixture = NotificationFixture::new(&brep);
        defect(
            executive()
                .extend_result_faces_prefix(&mut kernel, MarkType::Mark, &mut fixture.context())
                .unwrap_err(),
            "the offset B-rep is not there",
        );
        // an offset face without its surface, in the extension step
        let mut exec = executive();
        exec.set_offset_brep(one_face(false).0);
        defect(
            exec.extend_result_faces_prefix(&mut kernel, MarkType::Mark, &mut fixture.context())
                .unwrap_err(),
            "an offset face has no surface",
        );
        // the input face's links, each cut once with the public mutators: the caller's input
        let input = |e: SolidError, cause: OffsetFailure| {
            assert!(!e.is_defect(), "{e}");
            assert_eq!(e.offset_failure(), Some(&cause), "{e}");
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e}");
            assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER), "{e}");
        };
        let faceuse = brep.face(face).unwrap().faceuse.unwrap();
        let shell = brep.faceuse(faceuse).unwrap().shell.unwrap();
        let mut no_faceuse = one_face(true).0;
        no_faceuse.face_mut(face).unwrap().faceuse = None;
        input(
            select_offset_faceuse(&no_faceuse, face, false, false, OP_SOLID).unwrap_err(),
            OffsetFailure::FaceHasNoFaceuse { face },
        );
        let mut no_shell = one_face(true).0;
        no_shell.faceuse_mut(faceuse).unwrap().shell = None;
        input(
            select_offset_faceuse(&no_shell, face, false, false, OP_SOLID).unwrap_err(),
            OffsetFailure::FaceuseHasNoShell { faceuse },
        );
        let mut no_region = one_face(true).0;
        no_region.shell_mut(shell).unwrap().region = None;
        input(
            select_offset_faceuse(&no_region, face, true, false, OP_EXTENDED).unwrap_err(),
            OffsetFailure::ShellHasNoRegion { shell },
        );
        let mut no_mate = one_face(true).0;
        no_mate.faceuse_mut(faceuse).unwrap().mate = None;
        input(
            select_offset_faceuse(&no_mate, face, false, true, OP_SOLID).unwrap_err(),
            OffsetFailure::FaceuseHasNoMate { faceuse },
        );
    }

    #[test]
    fn a_missing_input_edgeuse_link_is_named() {
        // an edge use of the input with no edge, made with the public record mutator: it has
        // no edge, no mate and no radial, each the caller's input
        let (mut brep, face) = one_face(true);
        let shell = brep.face(face).unwrap().shell;
        let edgeuse = brep
            .add_edgeuse_record(crate::topology::Edgeuse {
                owner: crate::topology::EdgeuseOwner::Shell(Some(shell)),
                ..crate::topology::Edgeuse::default()
            })
            .unwrap();
        let input = |e: SolidError, cause: OffsetFailure| {
            assert!(!e.is_defect(), "{e}");
            assert_eq!(e.offset_failure(), Some(&cause), "{e}");
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e}");
            assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER), "{e}");
            assert_eq!(e.entity(), Some(EntityRef::Edgeuse(edgeuse)), "{e}");
        };
        input(
            input_edgeuse_edge(&brep, edgeuse, OP_SOLID).unwrap_err(),
            OffsetFailure::EdgeuseHasNoEdge { edgeuse },
        );
        input(
            input_edgeuse_mate(&brep, edgeuse, OP_EXTENDED).unwrap_err(),
            OffsetFailure::EdgeuseHasNoMate { edgeuse },
        );
        input(
            input_edgeuse_radial(&brep, edgeuse, OP_EXTENDED).unwrap_err(),
            OffsetFailure::EdgeuseHasNoRadial { edgeuse },
        );
    }

    /// TE-O-18 part 6 (#19851): the shell's difference missing an operand or its result,
    /// and a sheet's wall without a surface, are defects that say which (the conversion
    /// guide, rule 2), with the status of upstream's `NER`.
    #[test]
    fn a_missing_operand_result_or_wall_surface_is_a_defect_that_says_which() {
        let defect = |e: SolidError, says: &str| {
            assert!(e.is_defect(), "{e}");
            assert!(
                matches!(e.offset_failure(), Some(OffsetFailure::Defect { .. })),
                "{e}"
            );
            assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER), "{e}");
            assert!(e.to_string().contains(says), "{e}");
        };
        // the difference of an outward shell: the shell first, the input second
        let difference = |input: Option<Brep>, take: bool| {
            let original = source_brep();
            let mut fixture = NotificationFixture::new(&original);
            let mut input = input;
            let mut shell = Brep::new();
            shell.set_key(result_key(EntityRef::Brep(BrepId::from_index(0))).key);
            let mut kernel = Kernel::default();
            shell_difference_with(
                &mut kernel,
                &mut input,
                shell,
                0.25,
                1.0e-6,
                &mut fixture.context(),
                |_, _, primary, _, _| {
                    if take {
                        *primary = None;
                    }
                    Ok(true)
                },
            )
            .unwrap_err()
        };
        defect(
            difference(None, false),
            "an operand of the shell's difference is not there",
        );
        defect(difference(Some(source_brep()), true), "which holds none");
        let unassigned = {
            let original = source_brep();
            let mut fixture = NotificationFixture::new(&original);
            let mut input = Some(original);
            let shell = Brep::new();
            let mut kernel = Kernel::default();
            shell_difference_with(
                &mut kernel,
                &mut input,
                shell,
                0.25,
                1.0e-6,
                &mut fixture.context(),
                |_, _, _, _, _| Ok(false),
            )
            .unwrap_err()
        };
        assert!(unassigned.is_defect(), "{unassigned}");
        assert_eq!(unassigned.sm_status(), Some(SM_ERR));
        assert!(
            unassigned.to_string().contains("assigned no result"),
            "{unassigned}"
        );
        // squeezing a collapsed face's end edge out of an offset B-rep that is not there
        let mut kernel = Kernel::default();
        let original = source_brep();
        let mut fixture = NotificationFixture::new(&original);
        let mut exec = executive();
        let edgeuse = EdgeuseId::from_index(0);
        exec.relate_edgeuses(edgeuse, EdgeuseId::from_index(1));
        defect(
            exec.squeeze_collapsed_end_edge(&mut kernel, edgeuse, &mut fixture.context())
                .unwrap_err(),
            "the offset B-rep is not there",
        );
        // a wall of a thickened sheet without its surface
        let mut kernel = Kernel::default();
        let (mut brep, face) = one_face(false);
        let mut fixture = NotificationFixture::new(&brep);
        defect(
            put_planar_face_on_its_plane(&mut kernel, &mut brep, face, &mut fixture.context())
                .unwrap_err(),
            "has no surface",
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
