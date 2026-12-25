
    use super::*;
    use crate::curve::line::Line;
    use crate::error::ErrorKind;
    use crate::geom::attribute::{AttributeStore, ObjectKey};
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::vector2d::Vec2;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::surface::extend::Continuity;
    use crate::surface::plane::Plane;
    use crate::surface::side::BoxSide;
    use crate::topology::{Edge, Edgeuse, Face, Faceuse, ShellId, Vertex, Vertexuse};

    /// A net's sliver end is the end spans whose control rows all lie within the tolerance of the
    /// row at that end: with knots `0, 0, 0, h, 1, 1, 1` (degree 2) and rows at `x`, the first
    /// span's three rows within the tolerance end the net at `h`, and one of them past it keeps
    /// the whole net. The same from the high end; and a net all of whose rows coincide keeps its
    /// domain.
    #[test]
    fn a_sliver_end_is_a_span_whose_rows_lie_within_the_tolerance() {
        let rows = |xs: &[f64]| -> Vec<Vec<Vec3>> {
            xs.iter()
                .map(|&x| vec![Vec3::new(x, 0.0, 0.0), Vec3::new(x, 1.0, 0.0)])
                .collect()
        };
        let low = [0.0, 0.0, 0.0, 1e-6, 1.0, 1.0, 1.0];
        let high = [0.0, 0.0, 0.0, 1.0 - 1e-6, 1.0, 1.0, 1.0];
        let ends = |knots: &[f64], xs: &[f64]| without_sliver_ends(knots, 2, &rows(xs), 1e-5);
        assert_eq!(ends(&low, &[0.0, 4e-6, 9e-6, 1.0]), (1e-6, 1.0));
        assert_eq!(ends(&low, &[0.0, 4e-6, 2e-5, 1.0]), (0.0, 1.0));
        assert_eq!(ends(&high, &[0.0, 1.0 - 9e-6, 1.0, 1.0]), (0.0, 1.0 - 1e-6));
        assert_eq!(ends(&high, &[0.0, 1.0 - 2e-5, 1.0, 1.0]), (0.0, 1.0));
        assert_eq!(ends(&low, &[0.0, 0.0, 0.0, 0.0]), (0.0, 1.0));
    }

    #[test]
    fn planar_inset_reports_a_trim_build_failure() {
        use crate::error::topology::TopologyFailure;
        use crate::primitive::api_primitives::create_box;

        let mut kernel = Kernel::default();
        let mut body = create_box(&mut kernel, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let face = body.face_list()[0];
        let faceuse = crate::topology::face::p2::upward_faceuse(&body, face)
            .unwrap()
            .unwrap();
        let boundary = eu::faceuse_loopuses(&body, faceuse, false, None).unwrap()[0];
        let edgeuse = eu::loopuse_edgeuses(&body, boundary).unwrap()[0];
        eu::delete_uv_trim_curve(&mut body, edgeuse).unwrap();
        // Leave the use in the boundary walk but break its link back to the face.
        body.edgeuse_mut(edgeuse).unwrap().owner = crate::topology::EdgeuseOwner::Shell(None);

        let Err(error) = planar_inset_ready_for_stitch(&kernel, &body, &Relation::default()) else {
            panic!("the trim build failure was lost");
        };
        assert_eq!(
            error.topology_failure(),
            Some(&TopologyFailure::EdgeUseNotOnFace)
        );
    }

    #[test]
    fn planar_inset_propagates_a_stop_from_trim_creation() {
        use crate::kernel::CancelToken;
        use crate::primitive::api_primitives::create_box;

        let mut kernel = Kernel::default();
        let mut body = create_box(&mut kernel, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let face = body.face_list()[0];
        let faceuse = crate::topology::face::p2::upward_faceuse(&body, face)
            .unwrap()
            .unwrap();
        let boundary = eu::faceuse_loopuses(&body, faceuse, false, None).unwrap()[0];
        let edgeuse = eu::loopuse_edgeuses(&body, boundary).unwrap()[0];
        let edge = eu::edge(&body, edgeuse).unwrap().unwrap();
        let surface = body.face(face).unwrap().surface.as_ref().unwrap();
        let SurfaceKind::Plane(plane) = surface.kind() else {
            panic!("the box face should be planar");
        };
        let record = body.edge(edge).unwrap();
        // The drop is inside the edge's zone but far enough to check a trim tolerance raise.
        let shift = plane.position().z_axis() * (0.75 * record.tolerance);
        let interval = record.interval;
        let curve = record.curve.as_ref().unwrap();
        let start = curve.evaluate_point(&kernel, interval.min()).unwrap() + shift;
        let end = curve.evaluate_point(&kernel, interval.max()).unwrap() + shift;
        let mut shifted = Line::from_points(start, end, 3);
        shifted.edit_parameterization(&interval).unwrap();
        eu::delete_uv_trim_curve(&mut body, edgeuse).unwrap();
        body.edge_mut(edge).unwrap().curve = Some(Curve::from(shifted));

        // Allow the selection scans and then the poll before building the first face's trim.
        // With certification off, the tolerance raise polls while sampling the new trim.
        kernel.certify_geometry = false;
        let before_trim = (body.face_list().len() + body.edge_list().len() + 1) as u64;
        kernel.set_cancel_token(CancelToken::after_polls(before_trim + 1));
        let Err(error) = planar_inset_ready_for_stitch(&kernel, &body, &Relation::default()) else {
            panic!("trim creation should stop");
        };
        assert_eq!(error, SolidError::cancelled("topology::edgeuse::p3"));
    }

    #[test]
    fn a_planar_trim_past_the_support_line_needs_intersection() {
        let kernel = Kernel::default();
        let support = Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        let tol = 1e-5;
        let segments = |bottom| {
            let a = (Vec3::new(0.0, 0.0, bottom), 0.0);
            let b = (Vec3::new(1.0, 0.0, bottom), 0.0);
            let c = (Vec3::new(1.0, 0.0, 1.0), 0.0);
            let d = (Vec3::new(0.0, 0.0, 1.0), 0.0);
            [[a, b], [b, c], [c, d], [d, a]]
        };
        assert!(matches!(
            patch_contact(&kernel, &segments(0.0), &support, tol).unwrap(),
            PatchContact::Boundary(_)
        ));
        assert!(matches!(
            patch_contact(&kernel, &segments(-tol / 4.0), &support, tol).unwrap(),
            PatchContact::Undecided
        ));
    }

    /// A radial or face use missing from an edge use of the input is the caller's input
    /// (the conversion guide, rule 9): a caller can build such a body with the public record
    /// mutators, so each names its cause, not a defect.
    #[test]
    fn a_missing_input_edgeuse_radial_or_faceuse_is_named() {
        // an edge use in no loop and with no neighbour around its edge
        let mut original = Brep::new();
        let edgeuse = original
            .add_edgeuse_record(Edgeuse {
                owner: crate::topology::EdgeuseOwner::Shell(None),
                ..Edgeuse::default()
            })
            .unwrap();
        let input = |e: SolidError, cause: OffsetFailure| {
            assert!(!e.is_defect(), "{e}");
            assert_eq!(e.offset_failure(), Some(&cause), "{e}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
            assert_eq!(e.sm_status(), Some(SM_ERR_NULL_POINTER), "{e}");
            assert_eq!(e.entity(), Some(EntityRef::Edgeuse(edgeuse)), "{e}");
        };
        input(
            input_edgeuse_radial(&original, edgeuse).unwrap_err(),
            OffsetFailure::EdgeuseHasNoRadial { edgeuse },
        );
        input(
            input_edgeuse_faceuse(&original, edgeuse).unwrap_err(),
            OffsetFailure::EdgeuseHasNoFaceuse { edgeuse },
        );
    }

    /// The fork's tangency-labs/smlib@9d8ace9 (tangency-labs/solidcore#1795, WR-344):
    /// an edge whose mate failed is left out of the merge's no-SSI pairs in the
    /// tangent-sector branch too, not only the extended convex one. A tangent sector whose
    /// mate failed is intersected.
    #[test]
    fn fork_9d8ace9_unmated_tangent_sector_is_intersected() {
        let tangent = || Ok(true);
        let not_tangent = || Ok(false);
        // the fork's fix: an unmated edge is related in neither branch
        for extend_convex in [false, true] {
            assert!(!relates_mated_offsets(extend_convex, true, tangent).unwrap());
            assert!(!relates_mated_offsets(extend_convex, true, not_tangent).unwrap());
        }
        // a mated edge: related with extended convex edges, else when tangent
        assert!(relates_mated_offsets(true, false, not_tangent).unwrap());
        assert!(relates_mated_offsets(false, false, tangent).unwrap());
        assert!(!relates_mated_offsets(false, false, not_tangent).unwrap());
        // the tangency test is not evaluated where the fork short-circuits it
        let unreachable = || -> Result<bool> { Err(SolidError::sm_err("test: not evaluated")) };
        assert!(!relates_mated_offsets(true, true, unreachable).unwrap());
        assert!(relates_mated_offsets(true, false, unreachable).unwrap());
    }

    /// Runs `run` with empty notification stores keyed by arena identity.
    fn with_state<R>(run: impl FnOnce(&mut NotifyState<'_>) -> R) -> R {
        let mut records = topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key = |entity| loopuse::notify_ref(entity);
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key,
        };
        run(&mut NotifyState::from_env(&mut env))
    }

    fn executive() -> OffsetExecutive {
        OffsetExecutive::new(OffsetOperation::SolidOffset, 0.125, 1.0e-6)
    }

    #[test]
    fn periodic_events_keep_distinct_supports_and_roots() {
        use super::super::periodic_boundary::{record_boundary_end, BoundaryEnd};

        let first = BoundaryEnd {
            edgeuse: EdgeuseId::from_index(0),
            vertex: VertexId::from_index(0),
            seam: EdgeuseId::from_index(1),
            across: EdgeuseId::from_index(2),
            point: Vec3::new(1.0, 0.0, 0.0),
        };
        let other_support = BoundaryEnd {
            across: EdgeuseId::from_index(3),
            ..first
        };
        let other_root = BoundaryEnd {
            point: Vec3::new(2.0, 0.0, 0.0),
            ..first
        };
        // The other use of the same seam observes an otherwise identical event.
        let duplicate = BoundaryEnd {
            seam: EdgeuseId::from_index(4),
            ..first
        };
        // A second seam edge meeting the same branch vertex at the same root is another
        // constraint (#22792 review).
        let other_seam = BoundaryEnd {
            seam: EdgeuseId::from_index(5),
            ..first
        };
        // seam uses 1 and 4 are the two chart sides of edge 0; use 5 is edge 1's
        let seam_edge = |u: EdgeuseId| -> Result<EdgeId> {
            Ok(EdgeId::from_index(u32::from(u == EdgeuseId::from_index(5))))
        };
        for observations in [
            [first, other_support, other_root, duplicate, other_seam],
            [other_seam, duplicate, other_root, other_support, first],
        ] {
            let mut events = Vec::new();
            for event in observations {
                record_boundary_end(&mut events, event, seam_edge).unwrap();
            }
            assert_eq!(events.len(), 4);
            for expected in [first, other_support, other_root] {
                assert!(events.iter().any(|event| {
                    event.across == expected.across
                        && event.point == expected.point
                        && seam_edge(event.seam).unwrap() == EdgeId::from_index(0)
                }));
            }
            assert!(events
                .iter()
                .any(|event| seam_edge(event.seam).unwrap() == EdgeId::from_index(1)));
        }
    }

    fn add_use(brep: &mut Brep, min: f64, max: f64, length: f64) -> EdgeuseId {
        let mut curve = Line::from_points(Vec3::ZERO, Vec3::new(length, 0.0, 0.0), 3);
        let interval = Extent1d::from_raw(min, max);
        if length != 0.0 {
            curve.edit_parameterization(&interval).unwrap();
        }
        let edge = brep
            .add_edge_record(Edge {
                vertices: [VertexId::from_index(0); 2],
                edgeuses: Vec::new(),
                interval,
                tolerance: 0.0,
                curve: Some(Curve::from(curve)),
            })
            .unwrap();
        let edgeuse = brep
            .add_edgeuse_record(Edgeuse {
                edge: Some(edge),
                ..Edgeuse::default()
            })
            .unwrap();
        brep.edge_mut(edge).unwrap().edgeuses.push(edgeuse);
        edgeuse
    }

    /// An edge use on a unit-length B-spline line at height `y`.
    fn add_bspline_use(brep: &mut Brep, y: f64) -> EdgeuseId {
        let line = Line::from_points(Vec3::new(0.0, y, 0.0), Vec3::new(1.0, y, 0.0), 3);
        let curve = Curve::from(line.base_with_nurb().unwrap().into_owned());
        let edge = brep
            .add_edge_record(Edge {
                vertices: [VertexId::from_index(0); 2],
                edgeuses: Vec::new(),
                interval: Extent1d::from_raw(0.0, 1.0),
                tolerance: 0.0,
                curve: Some(curve),
            })
            .unwrap();
        let edgeuse = brep
            .add_edgeuse_record(Edgeuse {
                edge: Some(edge),
                ..Edgeuse::default()
            })
            .unwrap();
        brep.edge_mut(edge).unwrap().edgeuses.push(edgeuse);
        edgeuse
    }

    fn plane(z: f64) -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, z),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    /// A wire edge with real vertices and a primary/mate pair, as in the p9 split tests.
    fn wire_use(brep: &mut Brep, min: f64, max: f64) -> EdgeuseId {
        let mut curve = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3);
        let interval = Extent1d::from_raw(min, max);
        curve.edit_parameterization(&interval).unwrap();
        let v0 = brep.add_vertex(Vec3::ZERO).unwrap();
        let v1 = brep.add_vertex(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let edge = brep.add_edge(v0, v1).unwrap();
        let record = brep.edge_mut(edge).unwrap();
        record.interval = interval;
        record.curve = Some(Curve::from(curve));
        let mut primary = None;
        for (vertex, orientation) in [(v0, OrientType::Same), (v1, OrientType::Opposite)] {
            let vertexuse = brep
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(vertex),
                    ..Vertexuse::default()
                })
                .unwrap();
            let edgeuse = brep
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    owner: crate::topology::EdgeuseOwner::Shell(None),
                    vertexuse: Some(vertexuse),
                    orientation,
                    ..Edgeuse::default()
                })
                .unwrap();
            brep.vertexuse_mut(vertexuse).unwrap().owner =
                crate::topology::VertexuseOwner::Edgeuse(Some(edgeuse));
            brep.vertex_mut(vertex).unwrap().vertexuses.push(vertexuse);
            brep.edge_mut(edge).unwrap().edgeuses.push(edgeuse);
            primary.get_or_insert(edgeuse);
        }
        primary.unwrap()
    }

    fn split_entities(brep: &Brep) -> Vec<EntityRef> {
        brep.edges()
            .iter()
            .map(|(id, _)| EntityRef::Edge(id))
            .chain(brep.edgeuses().iter().map(|(id, _)| EntityRef::Edgeuse(id)))
            .chain(brep.vertices().iter().map(|(id, _)| EntityRef::Vertex(id)))
            .chain(
                brep.vertexuses()
                    .iter()
                    .map(|(id, _)| EntityRef::Vertexuse(id)),
            )
            .collect()
    }

    fn split_env<R>(
        brep_key: ObjectKey,
        entities: &[EntityRef],
        run: impl FnOnce(&mut NotifyEnv<'_>, &dyn Fn(EdgeId, i64) -> ObjectRef) -> R,
    ) -> R {
        let key = |entity| {
            let (index, type_code) = match entity {
                EntityRef::Edge(id) => (id.index(), edge::TYPE),
                EntityRef::Edgeuse(id) => (id.index(), eu::TYPE),
                EntityRef::Vertex(id) => (id.index(), vertex::TYPE),
                EntityRef::Vertexuse(id) => (id.index(), crate::topology::vertexuse::TYPE),
                _ => panic!("unexpected split fixture entity"),
            };
            ObjectRef {
                key: ObjectKey(
                    1_000_000 + u64::try_from(type_code).unwrap() * 1000 + u64::from(index),
                ),
                type_code,
            }
        };
        let mut records =
            topology::NotifyRecords::from(BTreeMap::from([(brep_key, topology::Topology::new())]));
        for &entity in entities {
            records.insert(key(entity).key, topology::Topology::new());
        }
        let mut attributes = AttributeStore::default();
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key,
        };
        run(&mut env, &|edge, kind| ObjectRef {
            key: ObjectKey(1000 + u64::from(edge.index())),
            type_code: kind,
        })
    }

    fn sync(
        executive: &mut OffsetExecutive,
        original: Option<EdgeuseId>,
        other: Option<EdgeuseId>,
    ) -> Result<SynchronizedEdgeuses> {
        let mut kernel = Kernel::default();
        let entities = executive
            .offset_brep()
            .map(split_entities)
            .unwrap_or_default();
        let brep_key = executive.offset_brep().map_or(ObjectKey(0), Brep::key);
        split_env(brep_key, &entities, |env, curve_ref| {
            executive.synchronize_offset_edgeuses(&mut kernel, original, other, env, curve_ref)
        })
    }

    #[test]
    fn settings_defaults_and_scalar_view() {
        for (code, operation) in [
            OffsetOperation::SolidOffset,
            OffsetOperation::NonManifoldOffset,
            OffsetOperation::Shell,
            OffsetOperation::LocalOperation,
            OffsetOperation::MachineOffset,
        ]
        .into_iter()
        .enumerate()
        {
            let executive = OffsetExecutive::new(operation, -3.25, 1.0e-12);
            assert_eq!(operation as usize, code);
            assert_eq!(executive.operation(), operation);
            assert!(!executive.inset());
            assert!(!executive.extend_convex_edges());
            assert!(!executive.merge_results());
            assert!(!executive.create_offset_solid());
            assert!(executive.shell_faces().is_empty());
            assert!(executive.offset_brep().is_none());
            let radians = 2.0 * PI / 180.0;
            assert_eq!(
                executive.tangency_tol_degrees().to_bits(),
                (radians * 180.0 / PI).to_bits()
            );
            assert_eq!(executive.offset_distance(), -3.25);
            assert_eq!(executive.approximation_tol_3d(), 1.0e-12);
        }
    }

    #[test]
    fn geometry_parameter_snapshot_preserves_custom_tangency_conversion_order() {
        for radians in [
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            1.0e-300,
            1.0e-12,
            PI,
            PI / 7.0,
            0.31,
        ] {
            let executive = OffsetExecutive::with_geometry_parameters(
                OffsetOperation::LocalOperation,
                -4.25,
                3.0e-8,
                radians,
            );
            assert_eq!(executive.operation(), OffsetOperation::LocalOperation);
            assert_eq!(executive.offset_distance(), -4.25);
            assert_eq!(executive.approximation_tol_3d(), 3.0e-8);
            assert_eq!(
                executive.tangency_tol_degrees().to_bits(),
                (radians * 180.0 / PI).to_bits()
            );
            assert!(!executive.inset());
            assert!(!executive.extend_convex_edges());
            assert!(!executive.merge_results());
            assert!(!executive.create_offset_solid());
        }
        // This value distinguishes upstream's order from precomputing 180 / PI.
        let radians = 0.31;
        assert_ne!(
            (radians * 180.0 / PI).to_bits(),
            (radians * (180.0 / PI)).to_bits()
        );
    }

    #[test]
    fn setters_are_independent_and_copy_shell_faces_without_deduplication() {
        let mut executive = executive();
        executive.set_inset(true);
        executive.set_extend_convex_edges(true);
        executive.set_merge_results(true);
        executive.set_create_offset_solid(true);
        executive.set_operation(OffsetOperation::MachineOffset);
        let f = FaceId::from_index(9);
        let mut faces = vec![f, FaceId::from_index(2), f];
        executive.set_shell_faces(&faces);
        faces.clear();
        assert_eq!(executive.shell_faces(), &[f, FaceId::from_index(2), f]);
        assert!(executive.inset() && executive.extend_convex_edges());
        assert!(executive.merge_results() && executive.create_offset_solid());
        assert_eq!(executive.operation(), OffsetOperation::MachineOffset);
        executive.set_shell_faces(&[]);
        assert!(executive.shell_faces().is_empty());
        executive.set_offset_brep(Brep::new());
        assert!(executive.offset_brep().unwrap().faces().is_empty());
        executive.set_inset(false);
        assert!(!executive.inset());
        assert!(executive.extend_convex_edges());
    }

    #[test]
    fn relations_deduplicate_but_do_not_choose_among_multiple_results() {
        let mut executive = executive();
        let a = EdgeuseId::from_index(2);
        let b = EdgeuseId::from_index(7);
        let c = EdgeuseId::from_index(8);
        assert_eq!(executive.offset_edgeuse(a), None);
        executive.relate_edgeuses(a, b);
        executive.relate_edgeuses(a, b);
        assert_eq!(executive.offset_edgeuse(a), Some(b));
        executive.relate_edgeuses(a, c);
        assert_eq!(executive.offset_edgeuse(a), None);
        executive.relate_edgeuses(c, b);
        assert_eq!(executive.offset_edgeuse(c), Some(b));
    }

    #[test]
    fn synchronization_null_original_and_empty_maps_do_not_need_a_brep() {
        let mut executive = executive();
        let r = sync(&mut executive, None, None);
        assert_eq!(
            outcome(&r),
            (ErrorKind::InvalidInput, Some(SM_ERR_NULL_POINTER), false),
            "{r:?}"
        );
        let a = EdgeuseId::from_index(100);
        assert_eq!(
            sync(&mut executive, Some(a), None).unwrap(),
            SynchronizedEdgeuses::default()
        );
    }

    #[test]
    fn unmapped_first_side_sorts_but_does_not_filter_the_other_side() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let high = add_use(&mut brep, 5.0, 6.0, 100.0);
        let low = add_use(&mut brep, 0.0, 1.0, 0.01);
        // Early return must not even ask for curves on the other side.
        let high_edge = edge_of(&brep, high).unwrap();
        let low_edge = edge_of(&brep, low).unwrap();
        brep.edge_mut(high_edge).unwrap().curve = None;
        brep.edge_mut(low_edge).unwrap().curve = None;
        let a = EdgeuseId::from_index(50);
        let b = EdgeuseId::from_index(51);
        executive.relate_edgeuses(b, high);
        executive.relate_edgeuses(b, low);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert_eq!(out.edgeuses, vec![None, None]);
        assert_eq!(out.other_edgeuses, vec![Some(low), Some(high)]);
        assert!(out.gaps.is_empty() && out.other_gaps.is_empty());
    }

    #[test]
    fn strict_ten_percent_removal_then_null_padding() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let small = add_use(&mut brep, 0.0, 1.0, 1.0);
        let large = add_use(&mut brep, 1.0, 2.0, 9.0);
        let original = EdgeuseId::from_index(90);
        executive.relate_edgeuses(original, small);
        executive.relate_edgeuses(original, large);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(original), None).unwrap();
        assert_eq!(out.edgeuses, vec![Some(large)]);
        assert_eq!(out.other_edgeuses, vec![None]);
        // Filtering is local; correspondence cardinality is not rewritten.
        assert_eq!(executive.offset_edgeuse(original), None);
    }

    #[test]
    fn zero_length_and_ten_equal_pieces_are_all_removed() {
        let k = &Kernel::default();
        let mut brep = Brep::new();
        let zero = add_use(&mut brep, 0.0, 0.0, 0.0);
        let mut uses = vec![zero];
        remove_small_stuff(k, &brep, &mut uses).unwrap();
        assert!(uses.is_empty());
        for i in 0..10 {
            uses.push(add_use(&mut brep, f64::from(i), f64::from(i + 1), 1.0));
        }
        remove_small_stuff(k, &brep, &mut uses).unwrap();
        assert!(uses.is_empty());
    }

    #[test]
    fn synchronization_second_side_is_filtered_before_its_empty_branch() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let keep = add_use(&mut brep, 0.0, 2.0, 2.0);
        let zero = add_use(&mut brep, 0.0, 0.0, 0.0);
        let a = EdgeuseId::from_index(80);
        let b = EdgeuseId::from_index(81);
        executive.relate_edgeuses(a, keep);
        executive.relate_edgeuses(b, zero);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert_eq!(out.edgeuses, vec![Some(keep)]);
        assert_eq!(out.other_edgeuses, vec![None]);
    }

    #[test]
    fn synchronization_filtered_first_side_still_leaves_second_unfiltered() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let zero = add_use(&mut brep, 0.0, 0.0, 0.0);
        let small = add_use(&mut brep, 0.0, 1.0, 1.0);
        let large = add_use(&mut brep, 1.0, 2.0, 9.0);
        let a = EdgeuseId::from_index(80);
        let b = EdgeuseId::from_index(81);
        executive.relate_edgeuses(a, zero);
        executive.relate_edgeuses(b, small);
        executive.relate_edgeuses(b, large);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert_eq!(out.edgeuses, vec![None, None]);
        assert_eq!(out.other_edgeuses, vec![Some(small), Some(large)]);
    }

    #[test]
    fn synchronization_matches_intervals_without_requiring_splits() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let high_a = add_use(&mut brep, 1.0, 2.0, 1.0);
        let low_a = add_use(&mut brep, 0.0, 1.0, 1.0);
        let low_b = add_use(&mut brep, 0.0, 1.0, 1.0);
        let high_b = add_use(&mut brep, 1.0, 2.0, 1.0);
        let a = EdgeuseId::from_index(80);
        let b = EdgeuseId::from_index(81);
        for offset in [high_a, low_a] {
            executive.relate_edgeuses(a, offset);
        }
        for offset in [low_b, high_b] {
            executive.relate_edgeuses(b, offset);
        }
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert_eq!(out.edgeuses, vec![Some(low_a), Some(high_a)]);
        assert_eq!(out.other_edgeuses, vec![Some(low_b), Some(high_b)]);
        assert!(out.gaps.is_empty() && out.other_gaps.is_empty());
    }

    #[test]
    fn synchronization_extracts_gaps_in_sorted_order() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let high = add_use(&mut brep, 4.0, 5.0, 1.0);
        let low = add_use(&mut brep, 0.0, 1.0, 1.0);
        let other = add_use(&mut brep, 2.0, 3.0, 1.0);
        let a = EdgeuseId::from_index(80);
        let b = EdgeuseId::from_index(81);
        executive.relate_edgeuses(a, high);
        executive.relate_edgeuses(a, low);
        executive.relate_edgeuses(b, other);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert!(out.edgeuses.is_empty() && out.other_edgeuses.is_empty());
        assert_eq!(out.gaps, vec![low, high]);
        assert_eq!(out.other_gaps, vec![other]);
    }

    #[test]
    fn bubble_sort_preserves_ties_and_unordered_comparisons() {
        let mut brep = Brep::new();
        let a = add_use(&mut brep, 1.0, 2.0, 1.0);
        let b = add_use(&mut brep, 1.0, 3.0, 1.0);
        let c = add_use(&mut brep, 0.0, 1.0, 1.0);
        let mut uses = vec![b, a, c];
        sort_edgeuses(&brep, &mut uses).unwrap();
        assert_eq!(uses, vec![c, b, a]);
        let a_edge = edge_of(&brep, a).unwrap();
        brep.edge_mut(a_edge).unwrap().interval = Extent1d::from_raw(f64::NAN, 1.0);
        let mut uses = vec![b, a, c];
        sort_edgeuses(&brep, &mut uses).unwrap();
        assert_eq!(uses, vec![b, a, c]);
    }

    #[test]
    fn break_insertion_skips_boundaries_and_continues_past_refused_splits() {
        let mut kernel = Kernel::default();
        let mut brep = Brep::new();
        let whole = wire_use(&mut brep, 0.0, 1.0);
        let equal = add_use(&mut brep, 0.0, 1.0, 1.0);
        let near = add_use(&mut brep, EFF_ZERO / 2.0, 1.0, 1.0);
        let max_break = add_use(&mut brep, 0.0, 0.5, 1.0);
        let edges = brep.edges().len();
        let insert = |brep: &mut Brep, kernel: &mut Kernel, uses: &[EdgeuseId]| {
            let mut to_split = vec![whole];
            let entities = split_entities(brep);
            let result = split_env(brep.key(), &entities, |env, curve_ref| {
                insert_breaks(
                    kernel,
                    brep,
                    uses,
                    &mut to_split,
                    &mut NotifyState::from_env(env),
                    curve_ref,
                )
            });
            (result, to_split)
        };
        // Editing disabled (the B-rep constructor's default): every split is
        // refused with SM_ERR, so the scan continues and nothing is split.
        let (result, to_split) = insert(&mut brep, &mut kernel, &[equal, near, max_break]);
        result.unwrap();
        assert_eq!(to_split, vec![whole]);
        assert_eq!(brep.edges().len(), edges);
        // Interior by the boundary test but within MakeVertexSplitEdge's scaled zero:
        // refused even with editing enabled.
        brep.set_editing_enabled(true);
        let exact = add_use(&mut brep, EFF_ZERO, 1.0, 1.0);
        let edges = brep.edges().len();
        let (result, to_split) = insert(&mut brep, &mut kernel, &[equal, near, exact]);
        result.unwrap();
        assert_eq!(to_split, vec![whole]);
        assert_eq!(brep.edges().len(), edges);
        assert!(!kernel.context.doing_boolean());
        // A strict interior break splits; the scan then reads the split use's CCW edge
        // use, which this hand-built wire use leaves unlinked (upstream would dereference
        // NULL), so it stops there: a defect (a B-rep the kernel made links every edge use
        // of a loop to its neighbours), with SM_ERR_NULL_POINTER.
        let (result, _) = insert(&mut brep, &mut kernel, &[max_break]);
        assert_eq!(
            outcome(&result),
            (ErrorKind::StageFailed, Some(SM_ERR_NULL_POINTER), true),
            "{result:?}"
        );
        assert_eq!(brep.edges().len(), edges + 1);
    }

    #[test]
    fn synchronization_without_editing_refuses_splits() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let part = add_use(&mut brep, 0.25, 1.0, 1.0);
        let whole = wire_use(&mut brep, 0.0, 1.0);
        let a = EdgeuseId::from_index(80);
        let b = EdgeuseId::from_index(81);
        executive.relate_edgeuses(a, part);
        executive.relate_edgeuses(b, whole);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert_eq!(out.edgeuses, vec![Some(part)]);
        assert_eq!(out.other_edgeuses, vec![Some(whole)]);
        assert_eq!(executive.offset_brep().unwrap().edges().len(), 2);
    }

    #[test]
    fn synchronization_reports_split_dependency_without_changing_relations() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let part = add_use(&mut brep, 0.25, 1.0, 1.0);
        let whole = wire_use(&mut brep, 0.0, 1.0);
        let a = EdgeuseId::from_index(80);
        let b = EdgeuseId::from_index(81);
        executive.relate_edgeuses(a, part);
        executive.relate_edgeuses(b, whole);
        brep.set_editing_enabled(true);
        executive.set_offset_brep(brep);
        // The split completes; the unlinked CCW edge use of the hand-built wire use then
        // stops the scan (see break_insertion_skips_boundaries_and_continues_past_refused_splits).
        let r = sync(&mut executive, Some(a), Some(b));
        assert_eq!(
            outcome(&r),
            (ErrorKind::StageFailed, Some(SM_ERR_NULL_POINTER), true),
            "{r:?}"
        );
        assert_eq!(executive.offset_brep().unwrap().edges().len(), 3);
        assert_eq!(executive.offset_edgeuse(a), Some(part));
        assert_eq!(executive.offset_edgeuse(b), Some(whole));
    }

    #[test]
    fn extraction_uses_midpoint_inclusive_containment_and_preserves_existing_gaps() {
        let mut brep = Brep::new();
        let a = add_use(&mut brep, 0.0, 2.0, 1.0);
        let b = add_use(&mut brep, 5.0, 6.0, 1.0);
        let radial = add_use(&mut brep, 1.0, 3.0, 1.0);
        let mut uses = vec![b, a];
        let mut gaps = vec![radial];
        extract_gaps(&brep, &mut uses, &[radial], &mut gaps).unwrap();
        assert_eq!(uses, vec![a]);
        assert_eq!(gaps, vec![radial, b]);
    }

    #[test]
    fn invalid_mapped_ids_return_errors_instead_of_panicking() {
        let mut executive = executive();
        executive.relate_edgeuses(EdgeuseId::from_index(80), EdgeuseId::from_index(u32::MAX));
        executive.set_offset_brep(Brep::new());
        assert!(matches!(
            sync(&mut executive, Some(EdgeuseId::from_index(80)), None),
            Err(SolidError::NotFound { .. })
        ));
    }

    #[test]
    fn extension_cache_hits_by_caller_identity_and_keeps_keys_distinct() {
        let kernel = Kernel::default();
        let mut executive = executive();
        let base = plane(0.0);
        let expected = base
            .extended_sides_keeping_parameters(
                &kernel,
                &BoxSide::ALL,
                Continuity::Ruled,
                0.125 * 5.0,
            )
            .unwrap()
            .surface;
        let first = executive
            .get_create_extended_surface(&kernel, 41, &base, 0.625)
            .unwrap();
        assert_eq!(
            first.natural_uv_domain_if_built(),
            expected.natural_uv_domain_if_built()
        );
        let first_point = first
            .evaluate_point(
                &kernel,
                first.natural_uv_domain_if_built().evaluate(0.5, 0.5),
            )
            .unwrap();
        // A cached identity does not evaluate even a different/malformed supplied base.
        let broken = Surface::from(BSplineSurface::new());
        let cached = executive
            .get_create_extended_surface(&kernel, 41, &broken, 0.625)
            .unwrap();
        assert_eq!(
            cached
                .evaluate_point(
                    &kernel,
                    cached.natural_uv_domain_if_built().evaluate(0.5, 0.5)
                )
                .unwrap(),
            first_point
        );
        let other = executive
            .get_create_extended_surface(&kernel, 42, &plane(7.0), 0.625)
            .unwrap();
        assert_eq!(
            other
                .evaluate_point(
                    &kernel,
                    other.natural_uv_domain_if_built().evaluate(0.5, 0.5)
                )
                .unwrap()
                .z,
            7.0
        );
        assert_eq!(executive.extended_surfaces.len(), 2);
    }

    /// A round's margin is its net continued, past where its definition holds (#17373).
    /// The round's spine runs x = 0 to 10 and its supports x = 0 to 20, so its definition
    /// continued 15 before x = 0 leaves both supports and is refused; the margin of 15 is
    /// the net extended ruled on every side, the net itself over the face and its straight
    /// spine continued 15 past each end.
    #[test]
    fn a_rounds_margin_is_its_net_continued_past_its_supports() {
        let (kernel, pb) = crate::surface::extend::test_support::round_blend(1, true);
        let round = Surface::from(pb);
        let margin = 15.0;
        assert!(round
            .extended_sides_keeping_parameters(&kernel, &BoxSide::ALL, Continuity::Ruled, margin)
            .is_err());
        let mut executive = executive();
        let made = executive
            .get_create_extended_surface(&kernel, 7, &round, margin)
            .unwrap()
            .clone();
        assert!(
            matches!(made.kind(), SurfaceKind::BSpline(_)),
            "{:?}",
            made.kind()
        );
        let face = round.natural_uv_domain_with_nurb(&kernel).unwrap();
        let grown = made.natural_uv_domain_with_nurb(&kernel).unwrap();
        assert!(
            grown.min().x < face.min().x
                && grown.max().x > face.max().x
                && grown.min().y < face.min().y
                && grown.max().y > face.max().y,
            "{face:?} {grown:?}"
        );
        for i in 0..=4 {
            for j in 0..=4 {
                let uv = face.evaluate(f64::from(i) / 4.0, f64::from(j) / 4.0);
                let a = made.evaluate_point(&kernel, uv).unwrap();
                let b = round.evaluate_point(&kernel, uv).unwrap();
                assert!(a.distance(b) <= 1e-9, "{uv:?}: {a:?} {b:?}");
            }
        }
        let mid = 0.5 * (face.min().y + face.max().y);
        let end = |u: f64| made.evaluate_point(&kernel, Vec2::new(u, mid)).unwrap().x;
        assert!(end(grown.max().x) >= 25.0 - 1e-6, "{}", end(grown.max().x));
        assert!(end(grown.min().x) <= -15.0 + 1e-6, "{}", end(grown.min().x));
    }

    #[test]
    fn a_surface_is_extended_by_its_margin_none_by_zero_and_a_negative_one_is_refused() {
        let kernel = Kernel::default();
        let base = plane(0.0);
        let expected = base
            .extended_sides_keeping_parameters(&kernel, &BoxSide::ALL, Continuity::Ruled, 0.3)
            .unwrap()
            .surface;
        let mut executive = executive();
        let got = executive
            .get_create_extended_surface(&kernel, 1, &base, 0.3)
            .unwrap();
        assert_eq!(
            got.natural_uv_domain_if_built(),
            expected.natural_uv_domain_if_built()
        );
        let same = executive
            .get_create_extended_surface(&kernel, 2, &base, 0.0)
            .unwrap();
        assert_eq!(
            same.natural_uv_domain_if_built(),
            base.natural_uv_domain_if_built()
        );
        for refused in [-0.1, f64::NAN, f64::INFINITY] {
            assert!(executive
                .get_create_extended_surface(&kernel, 3, &base, refused)
                .is_err());
        }
        assert_eq!(executive.extended_surfaces.len(), 2);
    }

    /// A box offset by `d` either way: every face's offset is met `d` past (or inside) each
    /// edge and `d·√2` from each corner, so each face's margin is `d·√2` and one offset. An offset face takes the margin of the face use it was made from; one made
    /// from none, the body's largest.
    /// A local operation keeps an edge only where its faces, and the faces at its
    /// vertices, were given copies of their own surfaces: given no surfaces, every face is
    /// offset by the executive's distance and no edge is kept; given the box's faces with
    /// one moved, the edges away from it are kept, those touching it are not.
    #[test]
    fn a_local_operation_keeps_only_edges_whose_faces_keep_their_surfaces() {
        let mut kernel = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut kernel,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let faces = bp1::faces(&brep, None).unwrap();
        let mut executive = OffsetExecutive::new(OffsetOperation::LocalOperation, 0.125, 1.0e-6);
        executive.keep_unmoved_edges(&brep).unwrap();
        assert!(executive.kept_edges.is_empty());
        assert!(executive.kept_edgeuses.is_empty());
        assert!(executive.kept_faceuses.is_empty());

        let surfaces = faces
            .iter()
            .map(|&f| brep.face(f).unwrap().surface.clone().unwrap())
            .collect();
        let moved = faces[0];
        executive.set_local_surfaces(&faces, surfaces, &[moved]);
        executive.keep_unmoved_edges(&brep).unwrap();
        // a box face's 4 vertices touch 8 of its 12 edges: the other 4 are kept
        let touching: BTreeSet<EdgeId> = bp1::vertices(&brep, None)
            .unwrap()
            .into_iter()
            .filter(|&v| vertex::faces(&brep, v).unwrap().contains(&moved))
            .flat_map(|v| vertex::edges(&brep, v, None).unwrap())
            .collect();
        assert_eq!(touching.len(), 8);
        let expected: BTreeSet<EdgeId> = bp1::edges(&brep, None)
            .unwrap()
            .into_iter()
            .filter(|e| !touching.contains(e))
            .collect();
        assert_eq!(expected.len(), 4);
        assert_eq!(executive.kept_edges, expected);
        // each edge has four uses: two per face, one on each of its face uses
        assert_eq!(executive.kept_edgeuses.len(), 16);
        // only the single face opposite `moved` keeps all its edges and vertices: 2 face uses
        assert_eq!(executive.kept_faceuses.len(), 2);
    }

    /// The reach's edge bounds ([`super::super::reach::EdgeBounds`]) live for one local
    /// operation: setting its surfaces forgets them, and so does clearing its relations.
    #[test]
    fn a_local_operations_edge_bounds_are_forgotten_with_its_surfaces() {
        let mut executive = OffsetExecutive::new(OffsetOperation::LocalOperation, 0.125, 1.0e-6);
        executive.edge_bounds.hold(EdgeId::from_index(3));
        assert_eq!(executive.edge_bounds.held(), 1);
        executive.set_local_surfaces(&[], Vec::new(), &[]);
        assert_eq!(executive.edge_bounds.held(), 0);
        executive.edge_bounds.hold(EdgeId::from_index(3));
        executive.clear_relations();
        assert_eq!(executive.edge_bounds.held(), 0);
    }

    #[test]
    fn a_box_face_margin_is_its_offset_corner_reach() {
        let mut kernel = Kernel::default();
        let mut brep = crate::primitive::api_primitives::create_box(
            &mut kernel,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let faces = bp1::faces(&brep, None).unwrap();
        let expected = 0.125 * 2.0_f64.sqrt() + 0.125;
        for (distance, inset) in [(0.125, false), (0.125, true)] {
            let mut executive =
                OffsetExecutive::new(OffsetOperation::SolidOffset, distance, 1.0e-6);
            executive.set_inset(inset);
            for &f in &faces {
                let faceuse =
                    super::super::p2::select_offset_faceuse(&brep, f, false, inset, "test")
                        .unwrap();
                executive
                    .record_extension_reach(&kernel, &mut brep, f, faceuse)
                    .unwrap();
                assert!((executive.original_extension_margin(f) - expected).abs() < 1e-12);
                executive.relate_faceuse(faceuse, FaceId::from_index(100));
            }
            assert!(
                (executive.offset_extension_margin(FaceId::from_index(100)) - expected).abs()
                    < 1e-12
            );
            assert!(
                (executive.offset_extension_margin(FaceId::from_index(101)) - expected).abs()
                    < 1e-12
            );
        }
    }

    #[test]
    fn failed_extensions_are_not_cached_and_can_be_retried() {
        let kernel = Kernel::default();
        let mut executive = executive();
        let broken = Surface::from(BSplineSurface::new());
        assert!(executive
            .get_create_extended_surface(&kernel, 1, &broken, 0.625)
            .is_err());
        assert!(executive.extended_surfaces.is_empty());
        assert!(executive
            .get_create_extended_surface(&kernel, 1, &plane(0.0), 0.625)
            .is_ok());
    }

    #[test]
    fn sidewalls_handle_null_missing_ambiguous_and_single_mappings() {
        let mut kernel = Kernel::default();
        let mut executive = executive();
        // B-spline edge curves (a Line whose parameterisation was edited carries no NURB)
        let mut original_brep = Brep::new();
        let original = add_bspline_use(&mut original_brep, 0.0);
        let mut offset_brep = Brep::new();
        let offset = add_bspline_use(&mut offset_brep, 1.0);
        executive.set_offset_brep(offset_brep);
        executive
            .build_side_wall_of_edgeuse(&mut kernel, &mut original_brep, None)
            .unwrap();
        executive
            .build_side_wall_of_edgeuse(&mut kernel, &mut original_brep, Some(original))
            .unwrap();
        // the ruled blend across the two B-reps runs; the closing face is made by
        // topology.brep_p8 (CreateFaceFromSurface) on the offset B-rep, a bare
        // `Brep::new()` here (no infinite region), and fails there
        executive.relate_edgeuses(original, offset);
        let r =
            executive.build_side_wall_of_edgeuse(&mut kernel, &mut original_brep, Some(original));
        assert!(r.is_err());
        assert!(!matches!(
            r,
            Err(SolidError::Unported {
                unit: "topology.brep_p8",
                ..
            })
        ));
        executive.relate_edgeuses(original, EdgeuseId::from_index(2));
        executive
            .build_side_wall_of_edgeuse(&mut kernel, &mut original_brep, Some(original))
            .unwrap();
    }

    #[test]
    fn excess_face_early_returns_and_actual_dependencies() {
        let mut kernel = Kernel::default();
        let mut executive = executive();
        let mut original = Brep::new();
        let mut result = Brep::new();
        executive
            .remove_excess_faces(&mut kernel, &mut original, &mut result)
            .unwrap();
        executive.set_merge_results(true);
        executive.set_shell_faces(&[FaceId::from_index(1)]);
        executive
            .remove_excess_faces(&mut kernel, &mut original, &mut result)
            .unwrap();
        executive.set_shell_faces(&[]);
        // RemoveFaces' editing-disabled refusal, which upstream ignores (cpp:2099-2102)
        // and the fork passes on (WR-658, tangency-labs/smlib 4803d6d)
        let editing_refused = |r: Result<()>| {
            assert!(
                matches!(&r, Err(e) if e.sm_status() == Some(1001)
                    && e.to_string().contains("editing is not enabled")),
                "{r:?}"
            );
        };
        // No result edge: the original's editing flag is not touched; the empty
        // deletion list still reaches RemoveFaces, which refuses on the result whose
        // editing is disabled.
        editing_refused(executive.remove_excess_faces(&mut kernel, &mut original, &mut result));
        assert!(!original.editing_enabled());
        add_use(&mut result, 0.0, 1.0, 1.0);
        add_use(&mut result, 0.0, 1.0, 2.0);
        // The edges evaluate and solve against the empty original; no result face is
        // close to it, so nothing is removed, and RemoveFaces refuses as above.
        editing_refused(executive.remove_excess_faces(&mut kernel, &mut original, &mut result));
        assert_eq!(result.edges().len(), 2);
        assert_eq!(result.edgeuses().len(), 2);
        assert!(result.faces().is_empty());
        // Each edge's solve leaves the original's editing enabled (cpp:2069–2072).
        assert!(original.editing_enabled());
        // ShrinkGeometry trims the two edge curves; without offset surfaces the
        // continuation's loops are empty (SM_SUCCESS)
        let (mut records, mut attributes) =
            (topology::NotifyRecords::new(), AttributeStore::default());
        OffsetExecutive::replace_implicit_offsets(
            &mut Kernel::default(),
            &mut result,
            1.0e-6,
            &mut NotificationStores {
                records: &mut records,
                attributes: &mut attributes,
                key_of: &loopuse::notify_ref,
            },
        )
        .unwrap();
        assert_eq!(result.edges().len(), 2);
    }

    #[test]
    fn removed_offset_faces_leave_every_correspondence_in_both_directions() {
        let mut exec = executive();
        let gone = FaceId::from_index(0);
        let kept = FaceId::from_index(1);
        let blend = FaceId::from_index(2);
        let faceuses = [FaceuseId::from_index(0), FaceuseId::from_index(1)];
        let edges = [EdgeId::from_index(0), EdgeId::from_index(1)];
        let vertices = [VertexId::from_index(0), VertexId::from_index(1)];
        for face in [gone, kept] {
            for source in faceuses {
                exec.relate_faceuse(source, face);
            }
            for source in edges {
                exec.relate_edge_face(source, face);
            }
            for source in vertices {
                exec.relate_vertex_face(source, face);
            }
            exec.relate_blend_face(blend, face);
        }
        exec.relate_blend_face(gone, kept);
        exec.relate_blend_face(gone, gone);
        exec.relate_blend_face(kept, gone);

        // Duplicate candidates and repeated cleanup are harmless. Original ids can
        // have the same numeric indices as result ids, but must remain related to kept.
        exec.forget_faces(&BTreeSet::from([gone])).unwrap();
        exec.forget_faces(&BTreeSet::from([gone])).unwrap();
        for source in faceuses {
            assert_eq!(exec.offset_faces(source), vec![kept]);
        }
        for source in edges {
            assert_eq!(exec.edge_to_faces.seconds(source), vec![kept]);
        }
        for source in vertices {
            assert_eq!(exec.vertex_to_faces.seconds(source), vec![kept]);
        }
        assert_eq!(exec.blend_to_faces.seconds(blend), vec![kept]);
        assert!(exec.blend_to_faces.seconds(gone).is_empty());
        assert!(exec.blend_to_faces.seconds(kept).is_empty());
        assert!(exec.faceuse_to_faces.firsts(gone).is_empty());
        assert!(exec.edge_to_faces.firsts(gone).is_empty());
        assert!(exec.vertex_to_faces.firsts(gone).is_empty());
        assert!(exec.blend_to_faces.firsts(gone).is_empty());
        assert_eq!(exec.blend_to_faces.firsts(kept), vec![blend]);

        exec.forget_faces(&BTreeSet::from([kept])).unwrap();
        assert!(exec.faceuse_to_faces.all_firsts().is_empty());
        assert!(exec.edge_to_faces.all_firsts().is_empty());
        assert!(exec.vertex_to_faces.all_firsts().is_empty());
        assert!(exec.blend_to_faces.all_firsts().is_empty());
        assert!(exec.blend_to_faces.all_seconds().is_empty());
    }

    /// `RemoveExcessFaces`: `m_vEUToEU` forgets the pairs whose result edge use belongs
    /// to a removed face or to no result edge, and keeps the rest.
    #[test]
    fn forget_seconds_drops_removed_and_dead_edgeuses() {
        let mut k = Kernel::default();
        let result = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            1.0,
            2.0,
            3.0,
        )
        .unwrap();
        let faces = bp1::faces(&result, None).unwrap();
        let removed = faces[0];
        let mut on_removed = None;
        let mut elsewhere = None;
        let mut live = BTreeSet::new();
        for e in bp1::edges(&result, None).unwrap() {
            for u in edge::edgeuses(&result, e, None, None).unwrap() {
                live.insert(u);
                if eu::face(&result, u).unwrap() == Some(removed) {
                    on_removed.get_or_insert(u);
                } else {
                    elsewhere.get_or_insert(u);
                }
            }
        }
        let (on_removed, elsewhere) = (on_removed.unwrap(), elsewhere.unwrap());
        let dead = EdgeuseId::from_index(100_000);
        let originals = [1, 2, 3].map(EdgeuseId::from_index);
        let mut x = executive();
        for (o, r) in originals.into_iter().zip([on_removed, elsewhere, dead]) {
            x.edgeuse_to_edgeuses.relate_pair(o, r).unwrap();
        }
        let gone = removed_faces_edgeuses(&result, &[removed]).unwrap();
        assert!(gone.contains(&on_removed) && !gone.contains(&elsewhere));
        forget_seconds(&mut x.edgeuse_to_edgeuses, &gone, Some(&live)).unwrap();
        assert_eq!(x.edgeuse_to_edgeuses.all_seconds(), vec![elsewhere]);
        assert_eq!(x.edgeuse_to_edgeuses.seconds(originals[1]), vec![elsewhere]);
    }

    #[test]
    fn implicit_offsets_are_replaced_by_approximations_of_their_base() {
        use crate::surface::offset_surface::OffsetSurface;
        let patch = || {
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap()
        };
        let kernel = Kernel::default();
        let offset = OffsetSurface::new(&kernel, 0.25, patch().into(), true, 0).unwrap();
        let mut brep = Brep::new();
        let (plain, _) = add_face(&mut brep, plane(0.0));
        let (offset_face, _) = add_face(&mut brep, Surface::from(offset));
        let (mut records, mut attributes) =
            (topology::NotifyRecords::new(), AttributeStore::default());
        let mut kernel = kernel;
        OffsetExecutive::replace_implicit_offsets(
            &mut kernel,
            &mut brep,
            1.0e-6,
            &mut NotificationStores {
                records: &mut records,
                attributes: &mut attributes,
                key_of: &loopuse::notify_ref,
            },
        )
        .unwrap();
        // the plane is untouched; the offset face gets the approximation of its base
        // offset (the bilinear patch at z = 0.25) and that surface's natural domain
        assert!(matches!(
            brep.face(plain).unwrap().surface.as_ref().unwrap().kind(),
            SurfaceKind::Plane(_)
        ));
        let face = brep.face(offset_face).unwrap();
        let surface = face.surface.as_ref().unwrap();
        assert!(matches!(surface.kind(), SurfaceKind::BSpline(_)));
        assert_eq!(face.uv_domain, surface.natural_uv_domain_if_built());
        let p = surface
            .evaluate_point(&kernel, Vec2::new(0.5, 0.5))
            .unwrap();
        assert!((p.z - 0.25).abs() < 1.0e-6, "{p:?}");

        // a plane is an SmBSplineSurface too (issue #1476): its offset is approximated
        let offset = OffsetSurface::new(&kernel, 0.25, plane(0.0), true, 0).unwrap();
        let mut brep = Brep::new();
        let (offset_face, _) = add_face(&mut brep, Surface::from(offset));
        OffsetExecutive::replace_implicit_offsets(
            &mut kernel,
            &mut brep,
            1.0e-6,
            &mut NotificationStores {
                records: &mut records,
                attributes: &mut attributes,
                key_of: &loopuse::notify_ref,
            },
        )
        .unwrap();
        let surface = brep.face(offset_face).unwrap().surface.clone().unwrap();
        assert!(matches!(surface.kind(), SurfaceKind::BSpline(_)));
        let mid = surface.natural_uv_domain_if_built().mid();
        let p = surface.evaluate_point(&kernel, mid).unwrap();
        assert!((p.z - 0.25).abs() < 1.0e-6, "{p:?}");

        // a base that is not a B-spline surface (here an offset surface) is SM_ERR
        let inner = OffsetSurface::new(&kernel, 0.25, plane(0.0), true, 0).unwrap();
        let offset = OffsetSurface::new(&kernel, 0.25, Surface::from(inner), true, 0).unwrap();
        let mut brep = Brep::new();
        add_face(&mut brep, Surface::from(offset));
        let status = OffsetExecutive::replace_implicit_offsets(
            &mut kernel,
            &mut brep,
            1.0e-6,
            &mut NotificationStores {
                records: &mut records,
                attributes: &mut attributes,
                key_of: &loopuse::notify_ref,
            },
        );
        // a kind the routine cannot handle, named with the base's type, with the status it
        // replaced
        assert_eq!(
            outcome(&status),
            (ErrorKind::Unsupported, Some(SM_ERR), false),
            "{status:?}"
        );
        let e = status.unwrap_err();
        assert_eq!(e.operation(), OP);
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::OffsetBaseKindUnsupported {
                surface_type: crate::surface::surface::p2::OFFSET_SURFACE_TYPE
            })
        );
    }

    /// The class, the status the goldens read and whether it is a defect, of `r`'s error.
    fn outcome<T: core::fmt::Debug>(r: &Result<T>) -> (ErrorKind, Option<i32>, bool) {
        let e = r.as_ref().unwrap_err();
        (e.kind(), crate::error::upstream_status(e), e.is_defect())
    }

    /// A missing link of a B-rep (the kernel's fault) is a defect; a missing argument is
    /// the caller's input. Both keep upstream's `SM_ERR_NULL_POINTER`.
    #[test]
    fn missing_links_are_defects_and_missing_arguments_input_with_their_status() {
        let null = Some(SM_ERR_NULL_POINTER);
        let mut executive = executive();
        // no edge use to synchronize: the caller's input
        let r = sync(&mut executive, None, None);
        assert_eq!(outcome(&r), (ErrorKind::InvalidInput, null, false), "{r:?}");
        let e = r.unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::EdgeuseNotGiven));
        // no vertex to offset: the caller's input
        let r = executive.build_offset_of_vertex(&Kernel::default(), &Brep::new(), None);
        assert_eq!(outcome(&r), (ErrorKind::InvalidInput, null, false), "{r:?}");
        let e = r.unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::VertexNotGiven));
        // a mapped edge use with no offset B-rep to read it in: the executive's fault
        let (a, b) = (EdgeuseId::from_index(80), EdgeuseId::from_index(81));
        executive.relate_edgeuses(a, b);
        let r = sync(&mut executive, Some(a), None);
        assert_eq!(outcome(&r), (ErrorKind::StageFailed, null, true), "{r:?}");
        assert_eq!(r.unwrap_err().operation(), OP);
    }

    /// The face-use offset: no face use is the caller's input; so is a face use of the
    /// input with no face, met when its edge uses are matched (a caller can build one), at
    /// the face use. Both keep `SM_ERR_NULL_POINTER`.
    #[test]
    fn the_face_use_offsets_missing_argument_and_links_keep_their_status() {
        let null = Some(SM_ERR_NULL_POINTER);
        let mut executive = executive();
        executive.set_offset_brep(Brep::new());
        let r = split_env(ObjectKey(0), &[], |env, curve_ref| {
            executive.build_offset_of_faceuse(
                &mut Kernel::default(),
                &mut Brep::new(),
                None,
                &mut None,
                &SsiData::default(),
                env,
                &loopuse::notify_ref,
                curve_ref,
            )
        });
        assert_eq!(outcome(&r), (ErrorKind::InvalidInput, null, false), "{r:?}");
        let e = r.unwrap_err();
        assert_eq!(e.offset_failure(), Some(&OffsetFailure::FaceuseNotGiven));
        let mut original = Brep::new();
        let faceuse = original.add_faceuse_record(Faceuse::default()).unwrap();
        let r = split_env(ObjectKey(0), &[], |env, _| {
            executive.map_edgeuses(
                &Kernel::default(),
                &mut original,
                faceuse,
                FaceId::from_index(0),
                env,
                &loopuse::notify_ref,
            )
        });
        assert_eq!(outcome(&r), (ErrorKind::InvalidInput, null, false), "{r:?}");
        let e = r.unwrap_err();
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::FaceuseHasNoFace { faceuse })
        );
        assert_eq!(e.entity(), Some(EntityRef::Faceuse(faceuse)));
        // a face of the input with no surface, met when the normals are compared: the
        // caller's input, at the face
        let (face, faceuse) = add_face(&mut original, plane(0.0));
        original.face_mut(face).unwrap().surface = None;
        let mut offset = Brep::new();
        let (offset_face, _) = add_face(&mut offset, plane(1.0));
        executive.set_offset_brep(offset);
        let r = split_env(ObjectKey(0), &[], |env, _| {
            executive.map_edgeuses(
                &Kernel::default(),
                &mut original,
                faceuse,
                offset_face,
                env,
                &loopuse::notify_ref,
            )
        });
        assert_eq!(outcome(&r), (ErrorKind::InvalidInput, null, false), "{r:?}");
        let e = r.unwrap_err();
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::FaceHasNoSurface { face })
        );
        // ... and an offset face with none: the offset's fault
        original.face_mut(face).unwrap().surface = Some(plane(0.0));
        let mut offset = executive.take_offset_brep().unwrap();
        offset.face_mut(offset_face).unwrap().surface = None;
        executive.set_offset_brep(offset);
        let r = split_env(ObjectKey(0), &[], |env, _| {
            executive.map_edgeuses(
                &Kernel::default(),
                &mut original,
                faceuse,
                offset_face,
                env,
                &loopuse::notify_ref,
            )
        });
        assert_eq!(outcome(&r), (ErrorKind::StageFailed, null, true), "{r:?}");
        assert!(r.unwrap_err().to_string().contains(OFFSET_FACE_NO_SURFACE));
    }

    /// A split the other side's break asks for can be refused (here: editing is off), so
    /// one side keeps more pieces than the other. The cap loop's read past the other side's
    /// list, a null pointer upstream, is named at the input's edge, with
    /// `SM_ERR_NULL_POINTER`.
    #[test]
    fn unpaired_pieces_after_a_refused_split_are_named_at_the_edge() {
        let mut executive = executive();
        let mut brep = Brep::new();
        let first_half = add_use(&mut brep, 0.0, 0.5, 1.0);
        let second_half = add_use(&mut brep, 0.5, 1.0, 1.0);
        let whole = wire_use(&mut brep, 0.0, 1.0);
        let (a, b) = (EdgeuseId::from_index(80), EdgeuseId::from_index(81));
        executive.relate_edgeuses(a, first_half);
        executive.relate_edgeuses(a, second_half);
        executive.relate_edgeuses(b, whole);
        executive.set_offset_brep(brep);
        let out = sync(&mut executive, Some(a), Some(b)).unwrap();
        assert_eq!(out.edgeuses, vec![Some(first_half), Some(second_half)]);
        assert_eq!(out.other_edgeuses, vec![Some(whole)]);
        let edge = EdgeId::from_index(9);
        assert_eq!(paired_other(&out, 0, edge), Ok(Some(whole)));
        let r = paired_other(&out, 1, edge);
        assert_eq!(
            outcome(&r),
            (ErrorKind::Unsupported, Some(SM_ERR_NULL_POINTER), false),
            "{r:?}"
        );
        let e = r.unwrap_err();
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::EdgeOffsetsUnpaired { edge })
        );
        assert_eq!(e.entity(), Some(EntityRef::Edge(edge)));
    }

    /// p1's helpers: a defect keeps the status of the site it replaced and says why; the
    /// trimmed curve the pipe fallback follows is missing for the caller's edge with no
    /// curve, else by a defect; and a call whose status upstream ignores passes a defect on.
    #[test]
    fn p1_helpers_keep_the_status_and_class_they_replace() {
        let null = Some(SM_ERR_NULL_POINTER);
        let e = present(None::<()>, NO_OFFSET).unwrap_err();
        assert_eq!(
            (e.kind(), crate::error::upstream_status(&e)),
            (ErrorKind::StageFailed, null)
        );
        assert!(e.is_defect() && e.to_string().contains(NO_OFFSET), "{e}");
        let e = defect(OFFSET_EDGE_NO_CURVE, SM_ERR);
        assert_eq!(crate::error::upstream_status(&e), Some(SM_ERR));
        assert_eq!(e.operation(), OP);
        // an offset edge with no curve, where the arc and line tests read one: SM_ERR
        let mut brep = Brep::new();
        let offset_use = add_use(&mut brep, 0.0, 1.0, 1.0);
        let offset_edge = edge_of(&brep, offset_use).unwrap();
        brep.edge_mut(offset_edge).unwrap().curve = None;
        let r = bspline_edge_curve(&brep, offset_edge);
        assert_eq!(
            outcome(&r),
            (ErrorKind::StageFailed, Some(SM_ERR), true),
            "{r:?}"
        );
        // the pipe fallback's curve: the input's edge with none is the caller's input
        let e = no_trimmed_curve(&brep, offset_edge);
        assert_eq!(
            (e.kind(), crate::error::upstream_status(&e), e.entity()),
            (
                ErrorKind::InvalidInput,
                null,
                Some(EntityRef::Edge(offset_edge))
            )
        );
        // ... and one with a B-spline curve kind whose trim gave none, a defect
        let line_use = add_use(&mut brep, 0.0, 1.0, 1.0);
        let e = no_trimmed_curve(&brep, edge_of(&brep, line_use).unwrap());
        assert_eq!(
            (e.kind(), crate::error::upstream_status(&e), e.is_defect()),
            (ErrorKind::StageFailed, null, true),
            "{e}"
        );
        // a curve of no B-spline kind (here a Hermite curve): named at the input's edge for
        // the pipe (`SM_ERR_NULL_POINTER`), and with `SM_ERR` for the arc and line tests
        let hermite = Curve::from(crate::curve::hermite_curve::HermiteCurve::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::Y,
            3,
        ));
        let curve_type = hermite.type_code();
        brep.edge_mut(offset_edge).unwrap().curve = Some(hermite);
        let e = no_trimmed_curve(&brep, offset_edge);
        assert_eq!(
            (e.kind(), crate::error::upstream_status(&e)),
            (ErrorKind::Unsupported, null)
        );
        assert_eq!(
            e.offset_failure(),
            Some(&OffsetFailure::CurveKindUnsupported {
                edge: Some(offset_edge),
                curve_type
            })
        );
        let r = bspline_edge_curve(&brep, offset_edge);
        assert_eq!(
            outcome(&r),
            (ErrorKind::Unsupported, Some(SM_ERR), false),
            "{r:?}"
        );
        assert_eq!(
            r.unwrap_err().offset_failure(),
            Some(&OffsetFailure::CurveKindUnsupported {
                edge: None,
                curve_type
            })
        );
        // a defect is passed on; another failure is a step that did not apply
        assert!(ignored_unless_defect(Err::<(), _>(defect(NO_OFFSET, SM_ERR))).is_err());
        assert_eq!(
            ignored_unless_defect(Err::<(), _>(failed(OffsetFailure::VertexNotGiven))),
            Ok(None)
        );
        assert_eq!(ignored_unless_defect(Ok(3)), Ok(Some(3)));
    }

    #[test]
    fn kernel_context_removal_uses_actual_editing_flag_and_releases_nested_mark() {
        let mut kernel = Kernel::default();
        let mut original = Brep::new();
        let mut result = Brep::new_with_infinite_region().unwrap();
        let mut exec = executive();
        exec.set_merge_results(true);
        // Native RemoveExcessFaces ignores the editing-disabled refusal from
        // RemoveFaces; the fork passes it on (WR-658, tangency-labs/smlib 4803d6d). No
        // traversal mark is acquired by that refused inner call.
        let r = exec.remove_excess_faces(&mut kernel, &mut original, &mut result);
        assert!(
            matches!(&r, Err(e) if e.sm_status() == Some(1001)
                && e.to_string().contains("editing is not enabled")),
            "{r:?}"
        );
        assert!(!result.editing_enabled());
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 1);
        result.set_editing_enabled(true);
        crate::geom::context::with_mark_lock(
            &mut kernel,
            crate::geom::context::ALL_MARKS,
            |kernel, mark| {
                assert_eq!(mark, MarkType::Mark);
                exec.remove_excess_faces(kernel, &mut original, &mut result)
                    .unwrap();
                assert!(kernel.context.is_mark_locked(mark));
                assert!(!kernel.context.is_mark_locked(MarkType::Mark2));
                assert_eq!(kernel.context.current_mark(MarkType::Mark2), 3);
            },
        )
        .unwrap();
        assert!(!kernel.context.is_mark_locked(MarkType::Mark));
        assert_eq!(kernel.context.current_mark(MarkType::Mark), 3);
    }

    fn excess_face_fixture() -> (Brep, EdgeId, FaceId, FaceId) {
        let mut result = Brep::new();
        let edgeuse = add_use(&mut result, 0.0, 1.0, 1.0);
        let edge_id = edge_of(&result, edgeuse).unwrap();
        let (first_face, first_use) = add_face(&mut result, plane(0.0));
        let (second_face, second_use) = add_face(&mut result, plane(1.0));
        let other = result
            .add_edgeuse_record(Edgeuse {
                edge: Some(edge_id),
                ..Edgeuse::default()
            })
            .unwrap();
        result.edge_mut(edge_id).unwrap().edgeuses.push(other);
        for (edgeuse, faceuse) in [(edgeuse, first_use), (other, second_use)] {
            let loopuse = result
                .add_loopuse_record(crate::topology::Loopuse {
                    faceuse: Some(faceuse),
                    start: crate::topology::LoopuseStart::Edgeuse(Some(edgeuse)),
                    ..crate::topology::Loopuse::default()
                })
                .unwrap();
            result.faceuse_mut(faceuse).unwrap().loopuses.push(loopuse);
            let record = result.edgeuse_mut(edgeuse).unwrap();
            record.owner = crate::topology::EdgeuseOwner::Loopuse(Some(loopuse));
            record.ccw = Some(edgeuse);
            record.cw = Some(edgeuse);
        }
        (result, edge_id, first_face, second_face)
    }

    fn prepare(
        executive: &mut OffsetExecutive,
        original: &Brep,
        first: EdgeuseId,
        other: EdgeuseId,
    ) -> Result<Option<(EdgeId, SynchronizedEdgeuses)>> {
        let entities = executive
            .offset_brep()
            .map(split_entities)
            .unwrap_or_default();
        let brep_key = executive.offset_brep().map_or(ObjectKey(0), Brep::key);
        split_env(brep_key, &entities, |env, curve_ref| {
            executive.prepare_offset_edgeuses(
                &mut Kernel::default(),
                original,
                first,
                other,
                &mut NotifyState::from_env(env),
                curve_ref,
            )
        })
    }

    #[test]
    fn shared_edge_preparation_preserves_shell_skip_and_validation_order() {
        let (mut original, edge, first_face, other_face) = excess_face_fixture();
        let first = original.edge(edge).unwrap().edgeuses[0];
        let other = original.edge(edge).unwrap().edgeuses[1];
        let mut exec = executive();
        assert_eq!(
            prepare(&mut exec, &original, first, other),
            Ok(Some((edge, SynchronizedEdgeuses::default())))
        );
        exec.set_shell_faces(&[first_face, other_face]);
        let missing = EdgeuseId::from_index(99);
        exec.relate_edgeuses(first, missing);
        exec.set_offset_brep(Brep::new());
        // The selected-face no-op precedes synchronization of the stale mapping.
        assert_eq!(prepare(&mut exec, &original, first, other), Ok(None));
        exec.set_extend_convex_edges(true);
        assert!(matches!(
            prepare(&mut exec, &original, first, other),
            Err(SolidError::NotFound { entity: EntityRef::Edgeuse(id), .. }) if id == missing
        ));
        // A missing first edge is checked before even reading the other face.
        // An edge use with no edge is a defect (the kernel links every edge use to its edge).
        original.edgeuse_mut(first).unwrap().edge = None;
        let r = prepare(&mut exec, &original, first, missing);
        assert_eq!(
            outcome(&r),
            (ErrorKind::StageFailed, Some(SM_ERR_NULL_POINTER), true),
            "{r:?}"
        );
    }

    #[test]
    fn shared_gap_tail_keeps_empty_success_deferred_errors_and_pipe_fallback() {
        let mut kernel = Kernel::default();
        let mut original = Brep::new();
        let original_use = add_use(&mut original, 0.0, 1.0, 1.0);
        let edge = edge_of(&original, original_use).unwrap();
        let mut exec = executive();
        assert_eq!(
            with_state(|state| exec.fill_offset_edgeuse_gaps(
                &mut kernel,
                &original,
                edge,
                &SynchronizedEdgeuses::default(),
                &[],
                state,
            )),
            Ok(())
        );
        assert!(exec.offset_brep().is_none());
        let mut result = Brep::new();
        // evaluates, but has no vertex use and no mate (upstream dereferences them)
        let live = add_use(&mut result, 0.0, 1.0, 1.0);
        let missing = EdgeuseId::from_index(99);
        exec.set_offset_brep(result);
        let fill = |exec: &mut OffsetExecutive, kernel: &mut Kernel, first, second| {
            let synchronized = SynchronizedEdgeuses {
                gaps: vec![first],
                other_gaps: vec![second],
                ..SynchronizedEdgeuses::default()
            };
            with_state(|state| {
                exec.fill_offset_edgeuse_gaps(kernel, &original, edge, &synchronized, &[], state)
            })
        };
        // Both failing gap fills (an edge use that is not there) are problems; both run,
        // then the pipe fallback (CreatePipeSweep): this fixture's offset B-rep has no
        // region to sweep into, a failure upstream returns too, not a missing call, and not
        // p1's; the offset B-rep is handed back
        let r = fill(&mut exec, &mut kernel, missing, missing);
        assert!(
            matches!(&r, Err(e) if !e.is_unported() && !e.is_defect() && e.operation() != OP),
            "{r:?}"
        );
        assert!(exec.offset_brep().is_some());
        // An edge use with no vertex use, met by either fill, is a defect: passed on, never
        // read as a gap left open, so the pipe is not swept
        for (first, second) in [(missing, live), (live, missing)] {
            let r = fill(&mut exec, &mut kernel, first, second);
            assert_eq!(
                outcome(&r),
                (ErrorKind::StageFailed, Some(SM_ERR_NULL_POINTER), true),
                "{r:?}"
            );
            assert!(r.unwrap_err().to_string().contains(EU_NO_VERTEXUSE));
            assert!(exec.offset_brep().is_some());
        }
    }

    #[test]
    fn excess_face_collection_requires_one_solution_and_strict_distance() {
        let (result, edge_id, first_face, second_face) = excess_face_fixture();
        let min_distance = 2.0 * 0.95;
        let mut solution = Solution::<CacheObject>::new();
        solution.start.solution_value = min_distance;
        let mut delete_faces = Vec::new();
        for solutions in [vec![], vec![solution], vec![solution, solution]] {
            collect_excess_faces(
                &result,
                edge_id,
                &solutions,
                min_distance,
                &[],
                &mut delete_faces,
            )
            .unwrap();
            assert!(delete_faces.is_empty());
        }
        for distance in [min_distance + 1.0, f64::NAN] {
            solution.start.solution_value = distance;
            collect_excess_faces(
                &result,
                edge_id,
                &[solution],
                min_distance,
                &[],
                &mut delete_faces,
            )
            .unwrap();
            assert!(delete_faces.is_empty());
        }
        solution.start.solution_value = min_distance - 0.01;
        collect_excess_faces(
            &result,
            edge_id,
            &[solution],
            min_distance,
            &[],
            &mut delete_faces,
        )
        .unwrap();
        assert_eq!(delete_faces, vec![first_face, second_face]);
    }

    #[test]
    fn excess_face_collection_deduplicates_stably_and_skips_shell_incident_edges() {
        let (result, edge_id, first_face, second_face) = excess_face_fixture();
        let mut solution = Solution::<CacheObject>::new();
        solution.start.solution_value = 0.0;
        let mut delete_faces = vec![second_face];
        for _ in 0..2 {
            collect_excess_faces(&result, edge_id, &[solution], 1.0, &[], &mut delete_faces)
                .unwrap();
        }
        assert_eq!(delete_faces, vec![second_face, first_face]);
        delete_faces.clear();
        collect_excess_faces(
            &result,
            edge_id,
            &[solution],
            1.0,
            &[second_face],
            &mut delete_faces,
        )
        .unwrap();
        assert!(delete_faces.is_empty());
        // An inset's negative minimum distance must not be replaced by its magnitude.
        collect_excess_faces(&result, edge_id, &[solution], -0.95, &[], &mut delete_faces).unwrap();
        assert!(delete_faces.is_empty());
    }

    #[test]
    fn original_brep_cache_builds_through_the_brep_box() {
        let kernel = Kernel::default();
        // The real cache constructor computes the B-rep box (query.brep) first.
        assert!(make_original_brep_cache(&kernel, &Brep::new()).is_ok());
    }

    #[test]
    fn original_brep_query_calls_live_solver_and_propagates_its_status() {
        let kernel = Kernel::default();
        let mut original = Brep::new();
        let cache = BrepCache::new(crate::geom::a_object::BREP_TYPE).unwrap();
        let keys = OriginalKeys::new(&original).unwrap();
        let e = solve_original_brep_point(&kernel, &mut original, &cache, &keys, Vec3::ZERO)
            .unwrap_err();
        assert_eq!(
            e.operation(),
            "intersect::topology_solver::p1::TopologyObjects::brep_trees"
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn original_brep_query_keys_records_by_their_geometry_owners() {
        let kernel = Kernel::default();
        let mut original = Brep::new();
        let first_use = add_use(&mut original, 0.0, 1.0, 1.0);
        let second_use = add_use(&mut original, 0.0, 1.0, 1.0);
        let first = edge_of(&original, first_use).unwrap();
        let second = edge_of(&original, second_use).unwrap();
        let custom = ObjectRef {
            key: ObjectKey(900),
            type_code: edge::TYPE,
        };
        let set_owner = |original: &mut Brep, edge_id: EdgeId, owner: ObjectRef| {
            original
                .edge_mut(edge_id)
                .unwrap()
                .curve
                .as_mut()
                .unwrap()
                .set_owner(Some(owner), None);
        };
        // A custom owner is the edge's identity; an unowned edge keeps its arena one.
        set_owner(&mut original, first, custom);
        let (_, keys) = make_original_brep_cache(&kernel, &original).unwrap();
        assert_eq!(keys.key(CacheObject::Edge(first)), custom);
        assert_eq!(keys.key(CacheObject::Curve(first)), custom);
        assert_eq!(
            keys.key(CacheObject::Edge(second)),
            arena_identity(CacheObject::Edge(second))
        );
        // One owner for two edges, or an owner naming another record, is rejected.
        set_owner(&mut original, second, custom);
        assert!(matches!(
            make_original_brep_cache(&kernel, &original),
            Err(SolidError::Unsupported { .. })
        ));
        set_owner(
            &mut original,
            second,
            arena_identity(CacheObject::Edge(first)),
        );
        set_owner(
            &mut original,
            first,
            arena_identity(CacheObject::Edge(second)),
        );
        assert!(make_original_brep_cache(&kernel, &original).is_ok());
        set_owner(&mut original, first, arena_identity(CacheObject::Brep));
        assert!(matches!(
            make_original_brep_cache(&kernel, &original),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn merge_clears_all_relations_and_preserves_upstream_transfer_order() {
        let mut kernel = Kernel::default();
        let mut original = Brep::new();
        for solid in [false, true] {
            let mut executive = executive();
            executive.set_offset_brep(Brep::new());
            executive.set_create_offset_solid(solid);
            executive.relate_edgeuses(EdgeuseId::from_index(1), EdgeuseId::from_index(2));
            // StitchIntoShell and StitchIntoSolid of the empty offset B-rep succeed (the
            // B-rep box is ported, query.brep); the merged B-rep is handed back
            let merged = executive
                .piecewise_merge(&mut kernel, &mut original, None)
                .unwrap();
            assert!(merged.faces().is_empty());
            assert!(executive.offset_brep().is_none());
            assert_eq!(executive.offset_edgeuse(EdgeuseId::from_index(1)), None);
        }
        let mut executive = executive();
        executive.set_merge_results(true);
        executive.set_offset_brep(Brep::new());
        executive.relate_edgeuses(EdgeuseId::from_index(1), EdgeuseId::from_index(2));
        // ShrinkGeometry of the (empty) offset B-rep succeeds; the merge itself needs
        // the caller's notification stores, and the temporary stays
        assert!(matches!(
            executive.piecewise_merge(&mut kernel, &mut original, None),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(executive.offset_brep().is_some());
        assert_eq!(executive.offset_edgeuse(EdgeuseId::from_index(1)), None);
    }

    #[test]
    fn relate_surface_pair_skips_destroyed_faces_without_surfaces() {
        let mut brep = Brep::new();
        let (live_a, _) = add_face(
            &mut brep,
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
        );
        let (live_b, _) = add_face(
            &mut brep,
            Surface::from(Plane::from_normal(Vec3::Z, Vec3::Z)),
        );
        let (destroyed, _) = add_face(
            &mut brep,
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Y)),
        );
        brep.face_mut(destroyed).unwrap().surface = None;

        let mut no_ssi = Relation::default();
        relate_surface_pair(&brep, &mut no_ssi, destroyed, live_a).unwrap();
        relate_surface_pair(&brep, &mut no_ssi, live_a, FaceId::from_index(999)).unwrap();
        assert!(no_ssi.all_firsts().is_empty());

        relate_surface_pair(&brep, &mut no_ssi, live_a, live_b).unwrap();
        assert_eq!(no_ssi.seconds(live_a), vec![live_b]);
        assert_eq!(no_ssi.seconds(live_b), vec![live_a]);
    }

    fn add_face(brep: &mut Brep, surface: Surface) -> (FaceId, FaceuseId) {
        let face = brep
            .add_face_record(Face {
                surface: Some(surface),
                uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                ..Face::new(ShellId::from_index(0))
            })
            .unwrap();
        let faceuse = brep
            .add_faceuse_record(Faceuse {
                face: Some(face),
                orientation: OrientType::Same,
                ..Faceuse::default()
            })
            .unwrap();
        brep.face_mut(face).unwrap().faceuse = Some(faceuse);
        (face, faceuse)
    }

    #[test]
    fn uv_boolean_bounds_return_a_failed_conversion() {
        let kernel = Kernel::default();
        // Rust-only error-path input: upstream ConvertTo3D dereferences the missing NURB.
        // The conversion's status is passed on (WR-658, tangency-labs/smlib 4803d6d), so no
        // initialized extent stands in for the box of a curve that was not converted.
        let mut curve = Curve::from(BSplineCurve::new(2));
        let r = uv_curve_bounding_box(&kernel, &mut curve);
        assert!(
            matches!(
                &r,
                Err(e) if e.operation() == "nurbs::b_spline_curve::p1::BSplineCurve::make_nurb"
                    && e.upstream_status() == Some(1001)
                    && e.nurbs_failure()
                        == Some(&crate::error::nurbs::NurbsFailure::BSpline(
                            crate::error::nurbs::BSplineFailure::NoNurbsForm
                        ))
            ),
            "{r:?}"
        );
        // the conversion's side effects before its failure stay
        let CurveKind::BSpline(curve) = curve.kind() else {
            panic!("expected the original B-spline kind");
        };
        assert_eq!(curve.dim(), 3);
    }

    #[test]
    fn uv_boolean_bounds_compute_converted_bspline_and_line_copies() {
        let kernel = Kernel::default();
        let spline = BSplineCurve::create_line_segment(
            3,
            Vec3::new(-2.0, 1.0, 8.0),
            Vec3::new(6.0, 1.0, 9.0),
        )
        .unwrap();
        let line = Line::from_points(Vec3::new(-2.0, 1.0, 0.0), Vec3::new(6.0, 1.0, 0.0), 2);
        for mut curve in [Curve::from(spline), Curve::from(line)] {
            let bbox = uv_curve_bounding_box(&kernel, &mut curve).unwrap();
            assert_eq!(bbox.min(), Vec3::new(-2.0, 1.0, 0.0));
            assert_eq!(bbox.max(), Vec3::new(6.0, 1.0, 0.0));
        }
    }

    fn face_env<R>(
        run: impl FnOnce(&mut NotifyEnv<'_>, &dyn Fn(EntityRef) -> ObjectRef) -> R,
    ) -> R {
        let mut records = topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let key = |_: EntityRef| ObjectRef {
            key: ObjectKey(1),
            type_code: edge::TYPE,
        };
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key,
        };
        run(&mut env, &|_| ObjectRef {
            key: ObjectKey(2),
            type_code: edge::TYPE,
        })
    }

    fn build_face(
        executive: &mut OffsetExecutive,
        original: &mut Brep,
        faceuse: Option<FaceuseId>,
        offset: &mut Option<Surface>,
    ) -> Result<()> {
        let mut kernel = Kernel::default();
        face_env(|env, offset_key_of| {
            executive.build_offset_of_faceuse(
                &mut kernel,
                original,
                faceuse,
                offset,
                &SsiData::default(),
                env,
                offset_key_of,
                &|_, type_code| ObjectRef {
                    key: ObjectKey(3),
                    type_code,
                },
            )
        })
    }

    #[test]
    fn face_prefix_handles_null_surface_and_selects_domain_constructor() {
        let mut executive = executive();
        let mut original = Brep::new();
        let (_, faceuse) = add_face(&mut original, plane(0.0));
        // NER(pFU) precedes the null-surface no-op.
        assert!(build_face(&mut executive, &mut original, None, &mut None).is_err());
        build_face(&mut executive, &mut original, Some(faceuse), &mut None).unwrap();
        executive.set_offset_brep(Brep::new());
        // A loopless face fails MakeFaceWithCurves (invalid input), whose status
        // upstream ignores: nothing is related, and the face took the surface.
        let mut offset = Some(plane(1.0));
        build_face(&mut executive, &mut original, Some(faceuse), &mut offset).unwrap();
        assert!(offset.is_none());
        assert!(executive.faceuse_to_faces.second(faceuse).is_none());
        let smaller = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.2, 0.2, 0.8, 0.8),
        ));
        let mut offset = Some(smaller.clone());
        // The 2D-boolean branch: the loopless face gives the planar face no curves,
        // and that MakeFaceWithCurves status is returned (SER) before the boolean,
        // with the offset surface still the caller's.
        match build_face(&mut executive, &mut original, Some(faceuse), &mut offset) {
            Err(error) => assert!(!error.is_unported(), "{error:?}"),
            Ok(()) => panic!("a loopless planar face must fail"),
        }
        assert!(offset.is_some());
        executive.set_operation(OffsetOperation::LocalOperation);
        let mut offset = Some(smaller);
        build_face(&mut executive, &mut original, Some(faceuse), &mut offset).unwrap();
        assert!(offset.is_none());
    }

    #[test]
    fn face_prefix_drops_uv_trim_curve_before_domain_boolean() {
        let mut executive = executive();
        let (mut original, _, face, _) = excess_face_fixture();
        let faceuse = original.face(face).unwrap().faceuse;
        original.face_mut(face).unwrap().uv_domain = Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0);
        executive.set_offset_brep(Brep::new());
        let mut offset = Some(plane(1.0));
        // Since topology.edgeuse_p3 (#117) builds the UV trim curve, the face prefix
        // runs the plane's DropCurve (wired by intersect.surface_drop_lib_p3, #136)
        // before the domain boolean; the fixture's edge use then has no vertex use to
        // set the curve on.
        match build_face(&mut executive, &mut original, faceuse, &mut offset).unwrap_err() {
            SolidError::InvalidInput { operation, reason } => {
                assert_eq!(operation, "topology::edgeuse::p1");
                assert!(reason.starts_with("SetUVTrimCurve"), "{reason}");
            }
            other => panic!("expected SetUVTrimCurve to fail, got {other:?}"),
        }
    }

    #[test]
    fn mapping_empty_faces_completes_orientation_selection() {
        let kernel = Kernel::default();
        let mut executive = executive();
        let mut original = Brep::new();
        let (_, original_use) = add_face(&mut original, plane(0.0));
        let mut result = Brep::new();
        let (face, _) = add_face(&mut result, plane(1.0));
        executive.set_offset_brep(result);
        face_env(|env, offset_key_of| {
            executive.map_edgeuses(
                &kernel,
                &mut original,
                original_use,
                face,
                env,
                offset_key_of,
            )
        })
        .unwrap();
    }

    #[test]
    fn mapping_kernel_context_is_bound_only_at_notification_boundary() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::context::Context;
        use crate::geom::object::NotifyOperation;
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::edge::NotificationStores;
        use crate::topology::topology::Topology;

        let caller = ObjectRef {
            key: ObjectKey(3101),
            type_code: 71,
        };
        let payload = ObjectRef {
            key: ObjectKey(3102),
            type_code: 72,
        };
        let result_key = ObjectRef {
            key: ObjectKey(3103),
            type_code: 73,
        };
        let mut kernel = Kernel::default();
        let kernel_events = callbacks::install(&mut kernel.context);
        let mut external_context = Context::default();
        let external_events = callbacks::install(&mut external_context);
        let mut records = topology::NotifyRecords::new();
        records.insert(caller.key, Topology::default());
        let mut attributes = AttributeStore::new();
        let key_of = |_entity| result_key;
        let notify = |env: &mut NotifyEnv<'_>| {
            if let Some(context) = env.context.as_deref_mut() {
                context.set_doing_boolean(true);
            }
            env.records
                .get_mut(&caller.key)
                .ok_or_else(|| SolidError::invalid_input(OP, "missing test topology"))?
                .set_user_index1(918);
            topology::notify(
                env.records,
                env.attributes,
                env.context.as_deref_mut(),
                NotifyOperation::PreEdit,
                caller,
                Some(payload),
                Some(result_key),
                None,
            )
        };
        // Kernel-bound state routes both callbacks to the actual kernel context.
        {
            let mut stores = NotificationStores {
                records: &mut records,
                attributes: &mut attributes,
                key_of: &key_of,
            };
            let mut state = NotifyState::from_kernel_stores(&mut stores);
            let mut mapping_kernel = MapKernel::Mutable(&mut kernel);
            mapping_kernel.with_env(&mut state, notify).unwrap();
        }
        assert_eq!(records.get(&caller.key).unwrap().user_index1(), 918);
        let event_matches = |events: &std::sync::Arc<std::sync::Mutex<Vec<callbacks::Event>>>| {
            let events = events.lock().unwrap();
            assert_eq!(events.len(), 2);
            for (name, event) in ["user", "system"].into_iter().zip(events.iter()) {
                assert_eq!(event.callback, name);
                assert_eq!(event.operation, NotifyOperation::PreEdit);
                assert_eq!(event.caller, caller);
                assert_eq!(event.data, [Some(payload), Some(result_key), None]);
            }
        };
        event_matches(&kernel_events);
        assert!(external_events.lock().unwrap().is_empty());
        assert!(kernel.context.doing_boolean());

        // Legacy None remains context-free and cannot fall through to Kernel.
        kernel.context.set_doing_boolean(false);
        records.get_mut(&caller.key).unwrap().set_user_index1(0);
        {
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &key_of,
            };
            let mut state = NotifyState::from_env(&mut env);
            let mut mapping_kernel = MapKernel::Read(&kernel);
            mapping_kernel.with_env(&mut state, notify).unwrap();
        }
        assert_eq!(records.get(&caller.key).unwrap().user_index1(), 918);
        assert!(!kernel.context.doing_boolean());
        assert_eq!(kernel_events.lock().unwrap().len(), 2);

        // Legacy Some uses its selected external context, not the supplied Kernel.
        records.get_mut(&caller.key).unwrap().set_user_index1(0);
        {
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: Some(&mut external_context),
                key_of: &key_of,
            };
            let mut state = NotifyState::from_env(&mut env);
            let mut mapping_kernel = MapKernel::Read(&kernel);
            mapping_kernel.with_env(&mut state, notify).unwrap();
        }
        assert_eq!(records.get(&caller.key).unwrap().user_index1(), 918);
        assert!(!kernel.context.doing_boolean());
        event_matches(&external_events);
    }

    fn strut_vertex_fixture() -> (Brep, VertexId, FaceuseId) {
        let mut original = Brep::new();
        let vertex = original.add_vertex_record(Vertex::default()).unwrap();
        let (_, faceuse) = add_face(&mut original, plane(0.0));
        let edgeuse = add_use(&mut original, 0.0, 1.0, 1.0);
        let vertexuse = original
            .add_vertexuse_record(Vertexuse {
                vertex: Some(vertex),
                owner: crate::topology::VertexuseOwner::Edgeuse(Some(edgeuse)),
                ..Vertexuse::default()
            })
            .unwrap();
        original
            .vertex_mut(vertex)
            .unwrap()
            .vertexuses
            .push(vertexuse);
        let loopuse = original
            .add_loopuse_record(crate::topology::Loopuse {
                faceuse: Some(faceuse),
                start: crate::topology::LoopuseStart::Edgeuse(Some(edgeuse)),
                ..crate::topology::Loopuse::default()
            })
            .unwrap();
        original
            .faceuse_mut(faceuse)
            .unwrap()
            .loopuses
            .push(loopuse);
        let record = original.edgeuse_mut(edgeuse).unwrap();
        record.owner = crate::topology::EdgeuseOwner::Loopuse(Some(loopuse));
        record.vertexuse = Some(vertexuse);
        record.ccw = Some(edgeuse);
        record.cw = Some(edgeuse);
        record.orientation = OrientType::Same;
        assert!(eu::is_strut(&original, edgeuse).unwrap());
        (original, vertex, faceuse)
    }

    #[test]
    fn vertex_strut_missing_or_unmapped_mate_returns_empty_geometry() {
        let kernel = Kernel::default();
        let mut executive = executive();
        let (mut original, vertex, faceuse) = strut_vertex_fixture();
        let (_, mate) = add_face(&mut original, plane(0.0));
        executive.set_offset_brep(Brep::new());
        for mate in [None, Some(mate)] {
            original.faceuse_mut(faceuse).unwrap().mate = mate;
            let offset = executive
                .build_offset_of_vertex(&kernel, &original, Some(vertex))
                .unwrap();
            assert!(offset.surface.is_none());
            assert!(offset.trim_curves.is_empty());
            assert!(offset.curve_orientations.is_empty());
        }
    }

    #[test]
    fn vertex_strut_mate_mapping_builds_geometry_and_preserves_primary_precedence() {
        let kernel = Kernel::default();
        let mut executive = executive();
        let (mut original, vertex, faceuse) = strut_vertex_fixture();
        let (_, mate) = add_face(&mut original, plane(0.0));
        original.faceuse_mut(faceuse).unwrap().mate = Some(mate);
        let (mut result, edge, cap_face, _) = excess_face_fixture();
        result.set_tolerance(1.0e-6);
        let curve = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::default(),
                executive.offset_distance() * 0.5,
                0.0,
                90.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        assert!(curve
            .is_arc(&kernel, 10, result.tolerance())
            .unwrap()
            .is_some());
        result.edge_mut(edge).unwrap().curve = Some(curve);
        let (empty_face, _) = add_face(&mut result, plane(0.0));
        executive.set_offset_brep(result);
        executive.relate_faceuse(mate, cap_face);
        let cap = executive
            .build_offset_of_vertex(&kernel, &original, Some(vertex))
            .unwrap();
        assert!(matches!(
            cap.surface.unwrap().kind(),
            SurfaceKind::BSpline(_)
        ));
        assert!(cap.trim_curves.is_empty());
        assert!(cap.curve_orientations.is_empty());
        executive.relate_faceuse(faceuse, empty_face);
        let offset = executive
            .build_offset_of_vertex(&kernel, &original, Some(vertex))
            .unwrap();
        assert!(offset.surface.is_none());
        assert!(offset.trim_curves.is_empty());
        assert!(offset.curve_orientations.is_empty());
    }

    #[test]
    fn vertex_null_is_rejected_and_isolated_vertex_uses_the_source_arena() {
        let kernel = Kernel::default();
        let mut executive = executive();
        let mut original = Brep::new();
        let point = Vec3::new(1.0, -2.0, 3.0);
        original.set_tolerance(1.0e-6);
        let vertex = original
            .add_vertex_record(Vertex {
                point,
                ..Vertex::default()
            })
            .unwrap();
        let mut result = Brep::new();
        result.set_tolerance(1.0e-3);
        let result_vertex = result
            .add_vertex_record(Vertex {
                point: Vec3::new(20.0, 30.0, 40.0),
                ..Vertex::default()
            })
            .unwrap();
        assert_eq!(vertex, result_vertex);
        executive.set_offset_brep(result);
        assert!(executive
            .build_offset_of_vertex(&kernel, &original, None)
            .is_err());
        let cap = executive
            .build_offset_of_vertex(&kernel, &original, Some(vertex))
            .unwrap();
        let surface = cap.surface.unwrap();
        assert!(matches!(surface.kind(), SurfaceKind::BSpline(_)));
        assert!(cap.trim_curves.is_empty());
        assert!(cap.curve_orientations.is_empty());
        let domain = surface.natural_uv_domain_if_built();
        for (u, v) in [(0.17, 0.29), (0.43, 0.61), (0.83, 0.79)] {
            let uv = Point2::new(
                (1.0 - u) * domain.min().x + u * domain.max().x,
                (1.0 - v) * domain.min().y + v * domain.max().y,
            );
            let sample = surface.evaluate_point(&kernel, uv).unwrap();
            assert!((sample.distance(point) - executive.offset_distance()).abs() < 1.0e-12);
        }
        assert_eq!(original.tolerance(), 1.0e-6);
        assert_eq!(executive.offset_brep().unwrap().tolerance(), 1.0e-3);
        with_state(|state| {
            executive.fill_gap_edgeuses_with_state(
                &mut Kernel::default(),
                EdgeId::from_index(u32::MAX),
                &[],
                &[],
                state,
            )
        })
        .unwrap();
    }

    #[test]
    fn notify_copies_edge_and_distinct_vertex_records_without_cross_arena_aliases() {
        let mut original = Brep::new();
        let mut result = Brep::new();
        let old = add_use(&mut original, 0.0, 1.0, 1.0);
        let new = add_use(&mut result, 0.0, 1.0, 1.0);
        // Different primary-use orientations must not swap endpoint metadata.
        for (brep, edgeuse, orientation) in [
            (&mut original, old, OrientType::Opposite),
            (&mut result, new, OrientType::Same),
        ] {
            let v1 = brep.add_vertex_record(Vertex::default()).unwrap();
            let v2 = brep.add_vertex_record(Vertex::default()).unwrap();
            let vu1 = brep
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v1),
                    ..Vertexuse::default()
                })
                .unwrap();
            let vu2 = brep
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v2),
                    ..Vertexuse::default()
                })
                .unwrap();
            let edge = edge_of(brep, edgeuse).unwrap();
            brep.edgeuse_mut(edgeuse).unwrap().vertexuse = Some(vu1);
            brep.edgeuse_mut(edgeuse).unwrap().orientation = orientation;
            let mate = brep
                .add_edgeuse_record(Edgeuse {
                    edge: Some(edge),
                    vertexuse: Some(vu2),
                    orientation: if orientation == OrientType::Same {
                        OrientType::Opposite
                    } else {
                        OrientType::Same
                    },
                    ..Edgeuse::default()
                })
                .unwrap();
            brep.edge_mut(edge).unwrap().edgeuses.push(mate);
            brep.edge_mut(edge).unwrap().vertices = if orientation == OrientType::Same {
                [v1, v2]
            } else {
                [v2, v1]
            };
        }
        let key = |entity| match entity {
            EntityRef::Edge(id) => ObjectRef {
                key: ObjectKey(10 + u64::from(id.index())),
                type_code: edge::TYPE,
            },
            EntityRef::Vertex(id) => ObjectRef {
                key: ObjectKey(20 + u64::from(id.index())),
                type_code: vertex::TYPE,
            },
            _ => panic!("unexpected notified entity"),
        };
        let offset_key = |entity| {
            let mut value = key(entity);
            value.key.0 += 100;
            value
        };
        let mut records = topology::NotifyRecords::new();
        for (entity, metadata) in [
            (EntityRef::Edge(EdgeId::from_index(0)), 37),
            (EntityRef::Vertex(VertexId::from_index(0)), 11),
            (EntityRef::Vertex(VertexId::from_index(1)), 53),
        ] {
            let mut record = topology::Topology::default();
            record.set_user_index1(metadata);
            records.insert(key(entity).key, record);
            records.insert(offset_key(entity).key, topology::Topology::default());
        }
        let mut attributes = AttributeStore::default();
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key,
        };
        notify_edge_and_vertices(
            &original,
            EdgeId::from_index(0),
            &result,
            EdgeId::from_index(0),
            &mut env,
            &offset_key,
        )
        .unwrap();
        // The public helper must still use these actual records and distinct
        // arena keys before EdgeuseOffset dereferences the wire use's null face.
        for entity in [
            EntityRef::Edge(EdgeId::from_index(0)),
            EntityRef::Vertex(VertexId::from_index(0)),
            EntityRef::Vertex(VertexId::from_index(1)),
        ] {
            env.records
                .insert(offset_key(entity).key, topology::Topology::default());
        }
        let mut exec = executive();
        exec.set_offset_brep(result);
        exec.relate_edgeuses(old, new);
        let status = exec.build_offset_of_edgeuses(
            &mut Kernel::default(),
            &mut original,
            old,
            old,
            MarkType::Mark,
            &mut env,
            &offset_key,
            &|edge, kind| ObjectRef {
                key: ObjectKey(1000 + u64::from(edge.index())),
                type_code: kind,
            },
        );
        assert!(
            matches!(&status, Err(SolidError::InvalidInput { reason, .. }) if *reason == "edge use without face"),
            "{status:?}"
        );
        for (entity, expected) in [
            (EntityRef::Edge(EdgeId::from_index(0)), 37),
            (EntityRef::Vertex(VertexId::from_index(0)), 53),
            (EntityRef::Vertex(VertexId::from_index(1)), 11),
        ] {
            assert_eq!(
                records.get(&offset_key(entity).key).unwrap().user_index1(),
                expected
            );
        }
        assert_eq!(
            edge::vertex(&original, EdgeId::from_index(0)).unwrap(),
            Some(VertexId::from_index(0))
        );
        assert_eq!(
            edge::start_vertex(&original, EdgeId::from_index(0)).unwrap(),
            Some(VertexId::from_index(1))
        );
    }

    

    /// `keep_source_tolerances` pairs each end of a matched edge with the original vertex
    /// it stands for, whichever way the matched uses run (tangency-labs/solidcraft#17624):
    /// a box's copy, matched once by the same edge use and once by its mate (the same edge
    /// run the other way), gives the loose start vertex's tolerance to that vertex only.
    #[test]
    fn keep_source_tolerances_pairs_ends_either_way() {
        let mut k = Kernel::default();
        let mut original = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let e = original.edges().ids().next().unwrap();
        let u = edge::edgeuses(&original, e, None, None).unwrap()[0];
        let start = use_vertex(&original, u).unwrap();
        let end = use_vertex(&original, eu::mate(&original, u).unwrap().unwrap()).unwrap();
        vertex::set_tolerance(&mut original, start, 1e-3, true, true).unwrap();
        let thin = vertex::tolerance(&original, end).unwrap();
        assert!(thin < 1e-3);
        for reversed in [false, true] {
            let mut result = original.clone_standing_for_self().unwrap();
            for v in [start, end] {
                result.vertex_mut(v).unwrap().tolerance = thin;
            }
            let matched = if reversed {
                eu::mate(&result, u).unwrap().unwrap()
            } else {
                u
            };
            keep_source_tolerances(&k, &original, u, e, &mut result, matched, e, 1e-6).unwrap();
            assert_eq!(
                vertex::tolerance(&result, start).unwrap(),
                1e-3,
                "{reversed}"
            );
            assert_eq!(vertex::tolerance(&result, end).unwrap(), thin, "{reversed}");
        }
    }

    /// `original` copied with every edge and vertex at `thin`, its edge `e` split at the
    /// middle of its interval: the copy, each piece with its use on `u`'s faceuse, and
    /// the split vertex.
    fn split_copy(
        k: &mut Kernel,
        original: &Brep,
        e: EdgeId,
        u: EdgeuseId,
        thin: f64,
    ) -> (Brep, Vec<(EdgeId, EdgeuseId)>, VertexId) {
        let mut result = original.clone_standing_for_self().unwrap();
        for v in result.vertices().ids().collect::<Vec<_>>() {
            result.vertex_mut(v).unwrap().tolerance = thin;
        }
        for x in result.edges().ids().collect::<Vec<_>>() {
            result.edge_mut(x).unwrap().tolerance = thin;
        }
        result.set_editing_enabled(true);
        let at = edge::interval(&result, e).unwrap().evaluate(0.5);
        let (a, z, split) =
            crate::heal::stitch::p1::make_vertex_split_edge(k, &mut result, e, at).unwrap();
        let on = eu::faceuse(original, u).unwrap();
        let pieces = [a.unwrap(), z.unwrap()]
            .into_iter()
            .map(|piece| {
                let uses = edge::edgeuses(&result, piece, None, None).unwrap();
                let use_on = uses
                    .into_iter()
                    .find(|&w| eu::faceuse(&result, w).unwrap() == on)
                    .unwrap();
                (piece, use_on)
            })
            .collect();
        (result, pieces, split.unwrap())
    }

    /// `MapEdgeuses`'s UV tolerance at the middle of `u` (`EFF_ZERO_SQRT * (1 + |uv|)`).
    fn uv_tol_at(k: &Kernel, b: &Brep, u: EdgeuseId) -> f64 {
        let mid = eu3::normalized_evaluate_read_only(k, b, u, 0.5, true, false)
            .unwrap()
            .point;
        EFF_ZERO_SQRT * (1.0 + mid.max_dimension())
    }

    /// A matched piece of a split original edge (`MapEdgeuses`'s drop fallback) takes
    /// the edge's tolerance, and its end on an original end that end's tolerance, run
    /// either way; the split vertex the original does not have takes no end's (only the
    /// edge's, which raising an edge gives its ends). A box's straight edge, ends loosened
    /// to 1e-3 and 2e-3 and the edge to 5e-4: pairing ends by UV tangents (one line's,
    /// parallel) gave the split vertex the far end's tolerance.
    #[test]
    fn a_split_piece_keeps_its_original_ends_tolerances_only() {
        let mut k = Kernel::default();
        let mut original = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let e = original.edges().ids().next().unwrap();
        let u = edge::edgeuses(&original, e, None, None).unwrap()[0];
        let start = use_vertex(&original, u).unwrap();
        let end = use_vertex(&original, eu::mate(&original, u).unwrap().unwrap()).unwrap();
        vertex::set_tolerance(&mut original, start, 1e-3, true, true).unwrap();
        vertex::set_tolerance(&mut original, end, 2e-3, true, true).unwrap();
        original.edge_mut(e).unwrap().tolerance = 5e-4;
        let thin = 1e-5;
        for reversed in [false, true] {
            let (mut result, pieces, split) = split_copy(&mut k, &original, e, u, thin);
            assert_eq!(pieces.len(), 2);
            for (piece, use_on) in pieces {
                let matched = if reversed {
                    eu::mate(&result, use_on).unwrap().unwrap()
                } else {
                    use_on
                };
                let tol = uv_tol_at(&k, &result, matched);
                keep_source_tolerances(&k, &original, u, e, &mut result, matched, piece, tol)
                    .unwrap();
                assert_eq!(edge::tolerance(&result, piece).unwrap(), 5e-4, "{reversed}");
            }
            assert_eq!(
                vertex::tolerance(&result, start).unwrap(),
                1e-3,
                "{reversed}"
            );
            assert_eq!(vertex::tolerance(&result, end).unwrap(), 2e-3, "{reversed}");
            // only the edge's, which an edge's tolerance gives its ends
            assert_eq!(
                vertex::tolerance(&result, split).unwrap(),
                5e-4,
                "{reversed}"
            );
        }
    }

    /// A piece of a split circle: a cylinder's rim, one closed edge on one vertex
    /// (loosened to 1e-3, the edge to 5e-4), split in half. Each half takes the edge's
    /// tolerance and its end on the rim's vertex that vertex's; the split vertex takes only
    /// the edge's. Pairing ends by UV tangents failed both ways: on the cap, where the
    /// rim's UV curve is a circle, each half's tangent at its middle is square to the whole
    /// rim's, so nothing was raised, not even the edge; on the side, where it is a line,
    /// the split vertex took the rim vertex's tolerance.
    #[test]
    fn a_split_circle_piece_keeps_the_rims_tolerances() {
        let mut k = Kernel::default();
        let mut original = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            5.0,
            10.0,
        )
        .unwrap();
        let rim = original
            .edges()
            .ids()
            .find(|&x| {
                let ends = edge::vertices(&original, x, None).unwrap();
                ends.len() == 1
            })
            .unwrap();
        let ring = edge::vertices(&original, rim, None).unwrap()[0].unwrap();
        vertex::set_tolerance(&mut original, ring, 1e-3, true, true).unwrap();
        original.edge_mut(rim).unwrap().tolerance = 5e-4;
        let thin = 1e-5;
        // the rim's use on the cylinder's side (its UV ends are the seam's two sides)
        // and on the cap (one UV point)
        for u in edge::edgeuses(&original, rim, None, None).unwrap() {
            let (mut result, pieces, split) = split_copy(&mut k, &original, rim, u, thin);
            assert_eq!(pieces.len(), 2);
            for (piece, use_on) in pieces {
                let tol = uv_tol_at(&k, &result, use_on);
                keep_source_tolerances(&k, &original, u, rim, &mut result, use_on, piece, tol)
                    .unwrap();
                assert_eq!(edge::tolerance(&result, piece).unwrap(), 5e-4, "{u:?}");
            }
            assert_eq!(vertex::tolerance(&result, ring).unwrap(), 1e-3, "{u:?}");
            assert_eq!(vertex::tolerance(&result, split).unwrap(), 5e-4, "{u:?}");
        }
    }

    /// `MapEdgeuses` pairs ends at its base UV tolerance, not at the scaled one it matched
    /// the uses with (tangency-labs/solidcraft#18010). A box's edge, start loosened to 2e-4,
    /// end to 1e-4, the edge to 5e-5, is split in the copy 40 base tolerances before its
    /// end: the long piece, met first round the face, has its middle 20 base tolerances from
    /// the edge's, so scales 1 and 10 miss it and it matches at 100, which the split end is
    /// also within. The split end, farther from the end in space than the end's tolerance,
    /// takes only the edge's tolerance; the piece's start still takes the start's.
    #[test]
    fn a_piece_matched_at_a_scaled_tolerance_pairs_ends_at_the_base_one() {
        let mut k = Kernel::default();
        let mut original = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let e = original.edges().ids().next().unwrap();
        let u = edge::edgeuses(&original, e, None, None).unwrap()[0];
        let start = use_vertex(&original, u).unwrap();
        let end = use_vertex(&original, eu::mate(&original, u).unwrap().unwrap()).unwrap();
        vertex::set_tolerance(&mut original, start, 2e-4, true, true).unwrap();
        vertex::set_tolerance(&mut original, end, 1e-4, true, true).unwrap();
        original.edge_mut(e).unwrap().tolerance = 5e-5;
        let uv = |k: &Kernel, b: &Brep, w: EdgeuseId, t: f64| {
            eu3::normalized_evaluate_read_only(k, b, w, t, true, false)
                .unwrap()
                .point
        };
        let base = uv_tol_at(&k, &original, u);
        let (uv_start, uv_end) = (uv(&k, &original, u, 0.0), uv(&k, &original, u, 1.0));
        let mut result = original.clone_standing_for_self().unwrap();
        for v in result.vertices().ids().collect::<Vec<_>>() {
            result.vertex_mut(v).unwrap().tolerance = 1e-5;
        }
        for x in result.edges().ids().collect::<Vec<_>>() {
            result.edge_mut(x).unwrap().tolerance = 1e-5;
        }
        result.set_editing_enabled(true);
        let interval = edge::interval(&result, e).unwrap();
        let frac = 40.0 * base / uv_start.distance(uv_end);
        // the edge's parameter runs with its use's (from its start) or against it
        let forward = uv(&k, &result, u, 0.0).distance(uv_start) < base;
        let at = interval.evaluate(if forward { 1.0 - frac } else { frac });
        let (a, z, split) =
            crate::heal::stitch::p1::make_vertex_split_edge(&mut k, &mut result, e, at).unwrap();
        let split = split.unwrap();
        let on = eu::faceuse(&original, u).unwrap();
        let use_on = |b: &Brep, piece: EdgeId| {
            edge::edgeuses(b, piece, None, None)
                .unwrap()
                .into_iter()
                .find(|&w| eu::faceuse(b, w).unwrap() == on)
                .unwrap()
        };
        let long = [a.unwrap(), z.unwrap()]
            .into_iter()
            .max_by(|&p, &q| {
                let len = |x| {
                    uv(&k, &result, use_on(&result, x), 0.0).distance(uv(
                        &k,
                        &result,
                        use_on(&result, x),
                        1.0,
                    ))
                };
                len(p).total_cmp(&len(q))
            })
            .unwrap();
        let long_use = use_on(&result, long);
        // the split end lies between the base and the scaled tolerance of the end in UV, and
        // farther from it in space than the end's tolerance
        let split_point = vertex::point(&result, split).unwrap();
        let split_end_uv = [
            uv(&k, &result, long_use, 0.0),
            uv(&k, &result, long_use, 1.0),
        ]
        .into_iter()
        .min_by(|p, q| p.distance(uv_end).total_cmp(&q.distance(uv_end)))
        .unwrap();
        let off = split_end_uv.distance(uv_end);
        assert!(off > base && off < 100.0 * base, "{off} {base}");
        let end_point = vertex::point(&original, end).unwrap();
        assert!(split_point.distance(end_point) > 1e-4);
        // the long piece's middle misses scales 1 and 10
        let piece_tol = uv_tol_at(&k, &result, long_use);
        let mid_off = uv(&k, &result, long_use, 0.5).distance(uv(&k, &original, u, 0.5));
        assert!(mid_off > 10.0 * piece_tol && mid_off < 100.0 * piece_tol);
        let face = eu::face(&original, u).unwrap().unwrap();
        let mut executive = executive();
        executive.set_offset_brep(result);
        face_env(|env, offset_key_of| {
            executive.map_edgeuses(&k, &mut original, on.unwrap(), face, env, offset_key_of)
        })
        .unwrap();
        let result = executive.required_offset_brep().unwrap();
        assert_eq!(edge::tolerance(result, long).unwrap(), 5e-5);
        assert_eq!(vertex::tolerance(result, start).unwrap(), 2e-4);
        // only the edge's, which raising an edge gives its ends
        assert_eq!(vertex::tolerance(result, split).unwrap(), 5e-5);
    }

    /// A matched use whose UV curve stops at its middle (a cubic with control points
    /// at 0, 1, 0, 1 of its chord: monotone, its derivative `3(1 - 2t)^2` zero at 0.5) is
    /// paired by its ends like any other; reading its UV tangent there raised a
    /// `PortInvariant` that aborted the whole offset. A NaN tolerance is near no end: the
    /// edge is raised and the vertices are not.
    #[test]
    fn a_use_stopping_at_its_middle_keeps_source_tolerances() {
        use crate::nurbs::math::CPoint;
        let mut k = Kernel::default();
        let mut original = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        let e = original.edges().ids().next().unwrap();
        let u = edge::edgeuses(&original, e, None, None).unwrap()[0];
        let start = use_vertex(&original, u).unwrap();
        let end = use_vertex(&original, eu::mate(&original, u).unwrap().unwrap()).unwrap();
        vertex::set_tolerance(&mut original, start, 1e-3, true, true).unwrap();
        original.edge_mut(e).unwrap().tolerance = 5e-4;
        let fresh = |original: &Brep| {
            let mut result = original.clone_standing_for_self().unwrap();
            for v in [start, end] {
                result.vertex_mut(v).unwrap().tolerance = 1e-5;
            }
            result.edge_mut(e).unwrap().tolerance = 1e-5;
            result
        };
        let mut result = fresh(&original);
        let uv = |b: &Brep, t: f64| {
            eu3::normalized_evaluate_read_only(&k, b, u, t, true, false)
                .unwrap()
                .point
        };
        let (a, z) = (uv(&result, 0.0), uv(&result, 1.0));
        let stalling = |from: Vec3, to: Vec3| {
            let pts: Vec<CPoint> = [0.0, 1.0, 0.0, 1.0]
                .into_iter()
                .map(|s| {
                    let p = from + (to - from) * s;
                    CPoint::new(p.x, p.y, 0.0, 1.0)
                })
                .collect();
            Curve::from(
                BSplineCurve::from_data(2, 3, 7, 3, &pts, &[0., 0., 0., 0., 1., 1., 1., 1.])
                    .unwrap(),
            )
        };
        result.edgeuse_mut(u).unwrap().uv_trim_curve = Some(stalling(a, z));
        if uv(&result, 0.0).distance(a) > 1e-12 {
            result.edgeuse_mut(u).unwrap().uv_trim_curve = Some(stalling(z, a));
        }
        assert!(uv(&result, 0.0).distance(a) <= 1e-12);
        assert!(uv(&result, 1.0).distance(z) <= 1e-12);
        let stalled = eu3::normalized_evaluate_read_only(&k, &result, u, 0.5, true, true)
            .unwrap()
            .first_deriv
            .unwrap();
        // no speed there: what is left is the direction the use leaves the point in, at the
        // length a zero tangent is given (#33566)
        assert!(stalled.length() < 1e-10, "{stalled:?}");
        keep_source_tolerances(&k, &original, u, e, &mut result, u, e, 1e-6).unwrap();
        assert_eq!(edge::tolerance(&result, e).unwrap(), 5e-4);
        assert_eq!(vertex::tolerance(&result, start).unwrap(), 1e-3);
        assert_eq!(vertex::tolerance(&result, end).unwrap(), 5e-4);
        let mut result = fresh(&original);
        keep_source_tolerances(&k, &original, u, e, &mut result, u, e, f64::NAN).unwrap();
        assert_eq!(edge::tolerance(&result, e).unwrap(), 5e-4);
        assert_eq!(vertex::tolerance(&result, start).unwrap(), 5e-4);
    }

    /// A box whose top is given a plane moved up 1, tilted 2 degrees (so not parallel:
    /// the given frame is kept as it came) and turned `deg` degrees in its own
    /// parameters, after `loosen` has loosened the box; the local operation's result.
    fn turned_top(deg: f64, loosen: impl FnOnce(&mut Brep)) -> (Brep, Result<()>) {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
            10.0,
        )
        .unwrap();
        loosen(&mut b);
        let top = bp1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = face::surface(&b, f).unwrap().unwrap();
                let mid = s
                    .natural_uv_domain_with_nurb(&k)
                    .unwrap()
                    .evaluate(0.5, 0.5);
                (s.evaluate_point(&k, mid).unwrap().z - 10.0).abs() < 1e-9
            })
            .unwrap();
        let own = face::surface(&b, top).unwrap().unwrap().clone();
        let SurfaceKind::Plane(plane) = own.kind() else {
            panic!("a box's top is a plane");
        };
        let q = *plane.position();
        let (s, c) = det::sin_cos(deg * PI / 180.0);
        let (x, y) = (
            q.x_axis() * c + q.y_axis() * s,
            q.y_axis() * c - q.x_axis() * s,
        );
        let (ts, tc) = det::sin_cos(2.0 * PI / 180.0);
        let tilt = |v: Vec3| Vec3::new(v.x, tc * v.y - ts * v.z, ts * v.y + tc * v.z);
        let given = Surface::from(Plane::new(
            q.origin() + Vec3::Z,
            tilt(x),
            tilt(y),
            plane.uv_scale(),
            &own.natural_uv_domain_with_nurb(&k).unwrap(),
        ));
        let done = crate::offset::offset_executive::p2::local_operation_simple(
            &mut k,
            &mut b,
            &[top],
            vec![given],
        );
        (b, done)
    }

    /// The vertex of `b` at `(x, y)`, on the top (z > 5) or the bottom.
    fn vertex_at(b: &Brep, x: f64, y: f64, top: bool) -> VertexId {
        b.vertices()
            .ids()
            .find(|&v| {
                let p = vertex::point(b, v).unwrap();
                (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6 && (p.z > 5.0) == top
            })
            .unwrap()
    }

    /// The edge of `b` between `v` and `w`.
    fn edge_between(b: &Brep, v: VertexId, w: VertexId) -> EdgeId {
        b.edges()
            .ids()
            .find(|&e| {
                let mut ends = edge::vertices(b, e, None).unwrap();
                ends.sort();
                let mut want = vec![Some(v), Some(w)];
                want.sort();
                ends == want
            })
            .unwrap()
    }

    /// A local operation given a top plane turned in its own parameters keeps the source
    /// tolerances on the images of their sources (WR-671). The face takes its UV curves to
    /// the given surface, so its edges are made where that surface carries them: at 30
    /// degrees the top is the face's square turned 30 degrees about the corner at the
    /// origin, and the box's top edge on y = 0 is the top edge from that corner along
    /// y = 0. Loosened one at a time (1e-3; an edge's tolerance grows its ends too):
    /// the corner's image alone takes the corner's tolerance, and the loose edge's image
    /// takes the edge's while the top edges at y = 10 stay thin.
    #[test]
    fn a_turned_top_keeps_source_tolerances_on_its_images() {
        for deg in [0.0, 30.0] {
            let (b, done) = turned_top(deg, |b| {
                let corner = vertex_at(b, 0.0, 0.0, true);
                vertex::set_tolerance(b, corner, 1e-3, true, true).unwrap();
            });
            done.unwrap_or_else(|e| panic!("{deg}: {e}"));
            let corner = vertex_at(&b, 0.0, 0.0, true);
            assert!((vertex::point(&b, corner).unwrap().z - 11.0).abs() < 1e-9);
            for v in b.vertices().ids() {
                let t = vertex::tolerance(&b, v).unwrap();
                assert_eq!(t >= 1e-3, v == corner, "{deg}: {v:?} {t}");
            }
            let (b, done) = turned_top(deg, |b| {
                let (corner, other) = (vertex_at(b, 0.0, 0.0, true), vertex_at(b, 10.0, 0.0, true));
                let e = edge_between(b, corner, other);
                edge::set_tolerance(b, e, 1e-3, true, true).unwrap();
            });
            done.unwrap_or_else(|e| panic!("{deg}: {e}"));
            let top_edges_at = |y: f64| -> Vec<EdgeId> {
                b.edges()
                    .ids()
                    .filter(|&e| {
                        let ends = edge::vertices(&b, e, None).unwrap();
                        let points: Vec<_> = ends
                            .iter()
                            .map(|v| vertex::point(&b, v.unwrap()).unwrap())
                            .collect();
                        points.iter().all(|p| p.z > 5.0)
                            && points.iter().any(|p| (p.y - y).abs() < 1e-6)
                    })
                    .collect()
            };
            let corner = vertex_at(&b, 0.0, 0.0, true);
            let image = top_edges_at(0.0)
                .into_iter()
                .find(|&e| {
                    let ends = edge::vertices(&b, e, None).unwrap();
                    ends.contains(&Some(corner))
                        && ends
                            .iter()
                            .all(|v| vertex::point(&b, v.unwrap()).unwrap().y.abs() < 1e-6)
                })
                .unwrap();
            assert!(edge::tolerance(&b, image).unwrap() >= 1e-3, "{deg}");
            let far = top_edges_at(10.0);
            assert!(!far.is_empty());
            for e in far {
                let t = edge::tolerance(&b, e).unwrap();
                assert!(t < 1e-3, "{deg}: {e:?} {t}");
            }
        }
    }

    /// The top turned a quarter turn: the face's square lands beside the box and the body
    /// built is refused as unsound, typed, with the box unchanged. Pairing the matched
    /// edges' ends by their 3D tangents, square to each other here, raised a
    /// `PortInvariant` instead.
    #[test]
    fn a_quarter_turned_top_is_refused_typed_not_a_port_invariant() {
        let (b, done) = turned_top(90.0, |_| ());
        let e = done.unwrap_err();
        assert!(!matches!(e, SolidError::PortInvariant { .. }), "{e}");
        assert!(
            matches!(
                e.failure().map(|f| &f.reason),
                Some(crate::error::Reason::Offset(OffsetFailure::Unsound { .. }))
            ),
            "{e}"
        );
        assert_eq!(
            (b.faces().len(), b.edges().len(), b.vertices().len()),
            (6, 12, 8)
        );
    }

    #[test]
    fn rim_vertex_move_fits_certifies_bspline_and_cone_neighbours() {
        let mut k = Kernel::default();
        let origin = crate::math::Point3::new(100_000.0, -200_000.0, 50_000.0);
        let mut cyl =
            crate::primitive::api_primitives::create_cylinder(&mut k, origin, 20_000.0, 30_000.0)
                .unwrap();
        let side = crate::query::api_queries::get_faces(&cyl)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    cyl.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .unwrap();
        let seam = face_edges(&cyl, side)
            .unwrap()
            .into_iter()
            .find(|&e| {
                edge::faces(&cyl, e, None)
                    .unwrap()
                    .iter()
                    .all(|&g| g == side)
            })
            .unwrap();
        let (Some(v), _) = edge::start_end_vertices(&cyl, seam).unwrap() else {
            panic!("cylinder seam must have start vertex");
        };
        let rim = vertex::edges(&cyl, v, None)
            .unwrap()
            .into_iter()
            .find(|&e| e != seam)
            .unwrap();
        let other = edge::faces(&cyl, rim, None)
            .unwrap()
            .into_iter()
            .find(|&g| g != side)
            .unwrap();

        // Convert the adjacent cap face to an explicit B-spline surface so `rim_vertex_move_fits`
        // must project and certify against a B-spline neighbour far from the origin.
        let orig = cyl.face(other).unwrap().surface.as_ref().unwrap().clone();
        let bs = crate::blend::fillet_section::station::as_b_spline(&k, &orig)
            .unwrap()
            .unwrap()
            .into_owned();
        let bs_domain = bs.natural_uv_domain();
        {
            let rec = cyl.face_mut(other).unwrap();
            rec.surface = Some(Surface::from(bs));
            rec.uv_domain = bs_domain;
        }
        vertex::set_tolerance(&mut cyl, v, 1e-4, true, true).unwrap();
        edge::set_tolerance(&mut cyl, seam, 1e-4, true, true).unwrap();
        edge::set_tolerance(&mut cyl, rim, 1e-4, true, true).unwrap();

        let p0 = vertex::point(&cyl, v).unwrap();
        // Small tangential shift on the B-spline cap stays within tolerance and is certified.
        let p_near = Vec3::new(p0.x + 2e-9, p0.y, p0.z);
        assert!(
            rim_vertex_move_fits(&k, &cyl, side, seam, v, p_near).unwrap(),
            "B-spline neighbour within tolerance must be certified"
        );
        // Shift normal to the B-spline cap past tolerance must be refused.
        let p_far = Vec3::new(p0.x, p0.y, p0.z + 1e-3);
        assert!(
            !rim_vertex_move_fits(&k, &cyl, side, seam, v, p_far).unwrap(),
            "B-spline neighbour outside tolerance must be refused"
        );
    }

    /// (#36794) No net is fitted for a face whose offset is proved to fold: the parabola
    /// `(-10, 0), (0, 10), (10, 0)`, its apex radius 10, offset by 11 towards its centre. Away
    /// from it the same distance does not fold, and its net is fitted and kept.
    #[test]
    fn a_folding_face_is_not_fitted_before_it_is_refused() {
        use crate::nurbs::b_spline_surface::p1::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use crate::offset::construction::sheets::sampled_net_memo_stats;
        use crate::offset::offset_executive::p2::{offset_brep_simple, OffsetOptions};
        let rows = [(-10.0, 0.0), (0.0, 10.0), (10.0, 0.0)]
            .map(|(x, y)| [0.0, 20.0].map(|z| CPoint::new(x, y, z, 1.0)).to_vec())
            .to_vec();
        let net = Nurb::new(
            rows,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(net, false));
        // a sheet has no outside: which way a distance's sign goes is the offset's to say, so the
        // offset itself is asked whether it folds
        let mut folding = 0;
        for distance in [11.0, -11.0, 9.0, -9.0] {
            let mut k = Kernel::default();
            let (mut sheet, _) =
                crate::topology::brep::sheet::sheet_of(&mut k, surface.clone(), &[], &[], 1e-6)
                    .unwrap();
            let coarse = runaway_fit_tolerance(&k, &sheet, distance, true, &[]).unwrap();
            assert_eq!(coarse, None);
            let fitted = sampled_net_memo_stats(&k).0;
            let options = OffsetOptions {
                distance,
                extend_convex_edges: true,
                merge_results: true,
            };
            let made = offset_brep_simple(&mut k, &mut sheet, options);
            let folds = made.is_err_and(|e| {
                matches!(
                    e.root_cause().failure().map(|f| &f.reason),
                    Some(crate::error::Reason::Offset(OffsetFailure::Folds { largest, .. }))
                        if (largest - 10.0).abs() < 1e-9
                )
            });
            assert_eq!(fitted, usize::from(!folds), "an offset by {distance}");
            folding += usize::from(folds);
        }
        assert_eq!(folding, 1, "only 11 towards the centre passes the radius");
    }

    /// "Certify geometry" off, the net standing in for an implicit offset is sampled, as a
    /// shell's sheets are; on, it is proved. On a degree (12, 4) loft through elliptical
    /// sections whose two spans join `C1` (multiplicity 11), offset by -1.2 at 1e-4: the
    /// certified net's bound is proved again from its numbers (`sheet_bound`) within the
    /// tolerance, and the two nets agree within the sum of their bounds at 41 × 41 points.
    #[test]
    fn a_fast_offset_net_is_sampled_and_agrees_with_the_certified_one() {
        use crate::math::Point2;
        use crate::nurbs::b_spline_surface::p1::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as Nurb;
        use solidcore_kernel::math::det::DetMath;
        let stations = [
            (-100.0, 300.0, 355.0, 0.0),
            (250.0, 330.0, 370.0, 20.0),
            (600.0, 360.0, 400.0, 60.0),
            (950.0, 320.0, 360.0, 10.0),
            (1100.0, 290.0, 330.0, 0.0),
        ];
        let rows: Vec<Vec<CPoint>> = (0..24)
            .map(|i| {
                let th = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * f64::from(i) / 23.0;
                stations
                    .iter()
                    .map(|&(x, a, b, c)| {
                        CPoint::new(x, a * th.det_sin(), b * th.det_cos() + c, 1.0)
                    })
                    .collect()
            })
            .collect();
        let mut uk = vec![0.0; 13];
        uk.extend([0.5; 11]);
        uk.extend([1.0; 13]);
        let mut vk = vec![0.0; 5];
        vk.extend([1.0; 5]);
        let base = Surface::from(BSplineSurface::from_nurb(
            Nurb::new(rows, 12, 4, uk, vk).unwrap(),
            false,
        ));
        let (d, tol) = (-1.2, 1e-4);
        let certified_kernel = Kernel::default();
        let fast_kernel = Kernel {
            certify_geometry: false,
            ..Kernel::default()
        };
        let offset = OffsetSurface::new(&certified_kernel, d, base.clone(), true, 0).unwrap();
        let (certified, certified_bound) =
            certified_offset_surface(&certified_kernel, &offset, tol).unwrap();
        let (fast, fast_bound) = certified_offset_surface(&fast_kernel, &offset, tol).unwrap();
        assert!(
            certified_bound <= tol && fast_bound <= tol,
            "{certified_bound} {fast_bound}"
        );
        let SurfaceKind::BSpline(net) = certified.kind() else {
            panic!("the certified sheet is a B-spline net")
        };
        let proved =
            crate::surface::offset_definition::sheet_bound(&certified_kernel, &base, net, d)
                .unwrap();
        assert!(
            proved <= tol,
            "the certified net proves {proved}, not within {tol}"
        );
        let mut gap: f64 = 0.0;
        for i in 0..=40 {
            for j in 0..=40 {
                let uv = Point2::new(f64::from(i) / 40.0, f64::from(j) / 40.0);
                let a = certified.evaluate_point(&certified_kernel, uv).unwrap();
                let b = fast.evaluate_point(&fast_kernel, uv).unwrap();
                gap = gap.max(a.distance(b));
            }
        }
        assert!(
            gap <= certified_bound + fast_bound + 1e-9,
            "the nets are {gap} apart"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
