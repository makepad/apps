
    use super::*;
    use crate::topology::{Edgeuse, EdgeuseOwner, Faceuse};

    /// A gap segment's end that the split takes for an end of an edge is that vertex and is
    /// skipped, while one inside the same edge splits it. The split measures along the edge
    /// from the end vertex against that vertex's tolerance: here 0.999 < 1, while the gap
    /// end is 1.00025 from the vertex in a straight line. A check by straight distance alone
    /// would try the split, get no split back and refuse the move (`SplitAtEdgeEnd`).
    #[test]
    fn a_gap_end_the_split_takes_for_an_edge_end_is_skipped_and_an_inner_one_splits() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::object::ObjectRef;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::RegionId;

        let mut kernel = Kernel::default();
        let mut b = create_box(&mut kernel, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        // as in the offset, which edits its B-rep
        b.set_editing_enabled(true);
        let at = |b: &Brep, v: VertexId| b.vertex(v).unwrap().point;
        let edges = bp1::edges(&b, None).unwrap();
        // the edge from (0, 0, 0) to (10, 0, 0)
        let (e, start) = edges
            .iter()
            .find_map(|&e| {
                let s = edge::start_vertex(&b, e).unwrap().unwrap();
                let t = edge::end_vertex(&b, e).unwrap().unwrap();
                let ends = [at(&b, s), at(&b, t)];
                let origin = ends.iter().position(|p| p.distance(Point3::ZERO) < 1e-9)?;
                let far = ends[1 - origin];
                (far.distance(Point3::new(10.0, 0.0, 0.0)) < 1e-9).then_some((e, [s, t][origin]))
            })
            .unwrap();
        // a loose edge (its search reach is 10 x 0.01 = 0.1) and a loose vertex at its start
        b.edge_mut(e).unwrap().tolerance = 0.01;
        b.vertex_mut(start).unwrap().tolerance = 1.0;
        let near_end = Point3::new(0.999, 0.05, 0.0);
        assert!(near_end.distance(Point3::ZERO) > 1.0);
        let inner = Point3::new(5.0, 0.0, 0.0);

        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let dummy = ObjectRef {
            key: ObjectKey(1),
            type_code: 0,
        };
        let key_of = |_: EntityRef| dummy;
        let curve_ref = |_: EdgeId, _: i64| dummy;
        let source_lists = |_: bool, _: RegionId| [dummy, dummy];
        let mut notifications = OffsetNotifications {
            records: &mut records,
            attributes: &mut attributes,
            original_key_of: &key_of,
            result_key_of: &key_of,
            original_curve_ref: &curve_ref,
            result_curve_ref: &curve_ref,
            boolean_source_lists: &source_lists,
            result_brep: dummy,
            merge_identities: None,
        };
        let mut exec = OffsetExecutive::new(OffsetOperation::LocalOperation, -0.2, b.tolerance());
        exec.split_edges_at_step_corners_in(
            &mut kernel,
            &mut b,
            &[near_end, inner],
            &mut notifications,
        )
        .unwrap();
        assert_eq!(bp1::edges(&b, None).unwrap().len(), edges.len() + 1);
        assert!(bp1::vertices(&b, None)
            .unwrap()
            .iter()
            .any(|&v| at(&b, v).distance(inner) < 1e-9));
    }

    /// Review 6470677437 of #37141: only the faces next to a closed strip are made to meet on its
    /// middle line. On a box, the faces next to its top are its four sides, not its bottom, and
    /// not a side that closed too.
    #[test]
    fn the_faces_next_to_a_closed_face_are_those_that_met_it_in_the_input() {
        use crate::primitive::api_primitives::create_box;

        let mut kernel = Kernel::default();
        let original = create_box(&mut kernel, Point3::ZERO, 10.0, 1.0, 10.0).unwrap();
        let mut exec =
            OffsetExecutive::new(OffsetOperation::LocalOperation, -0.2, original.tolerance());
        let faces = bp1::faces(&original, None).unwrap();
        for &f in &faces {
            let (upper, lower) = face2::faceuses(&original, f).unwrap();
            for fu in [upper, lower].into_iter().flatten() {
                exec.relate_faceuse(fu, f);
            }
        }
        let level = |z: f64| {
            let whole = |f: &FaceId| {
                face4::vertices(&original, *f, None, false, None)
                    .unwrap()
                    .iter()
                    .all(|&v| (original.vertex(v).unwrap().point.z - z).abs() < 1e-9)
            };
            *faces.iter().find(|f| whole(f)).unwrap()
        };
        let (top, bottom) = (level(10.0), level(0.0));
        let sides: Vec<FaceId> = faces
            .iter()
            .copied()
            .filter(|&f| f != top && f != bottom)
            .collect();
        let next_to = |gone: &[FaceId]| {
            let gone = gone.iter().copied().collect();
            exec.faces_next_to(&original, &original, top, &gone)
                .unwrap()
        };
        assert_eq!(next_to(&[top]), sides);
        assert_eq!(next_to(&[top, sides[0]]), sides[1..]);
    }

    /// Review 6470677437 of #37141: a vertex at a closed strip's corner stays where it is on a
    /// face that is not next to the strip, and one that moves drops the gaps its uses had stored.
    #[test]
    fn only_the_given_faces_move_to_the_middle_line_and_their_stored_gaps_are_dropped() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::object::ObjectRef;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::{vertex, RegionId};

        let mut kernel = Kernel::default();
        let mut b = create_box(&mut kernel, Point3::ZERO, 10.0, 1.0, 10.0).unwrap();
        b.set_editing_enabled(true);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let dummy = ObjectRef {
            key: ObjectKey(1),
            type_code: 0,
        };
        let key_of = |_: EntityRef| dummy;
        let curve_ref = |_: EdgeId, _: i64| dummy;
        let source_lists = |_: bool, _: RegionId| [dummy, dummy];
        let mut notifications = OffsetNotifications {
            records: &mut records,
            attributes: &mut attributes,
            original_key_of: &key_of,
            result_key_of: &key_of,
            original_curve_ref: &curve_ref,
            result_curve_ref: &curve_ref,
            boolean_source_lists: &source_lists,
            result_brep: dummy,
            merge_identities: None,
        };
        // the box's top as the strip, 1 wide
        let end = |x: f64| {
            let at = |y: f64| Point3::new(x, y, 10.0);
            (at(0.0), at(1.0), at(0.5))
        };
        let ends = [end(0.0), end(10.0)];
        let vertices = bp1::vertices(&b, None).unwrap();
        let points = |b: &Brep| -> Vec<Point3> {
            vertices
                .iter()
                .map(|&v| b.vertex(v).unwrap().point)
                .collect()
        };
        let start = points(&b);
        let at = |i: usize| start[i];
        let corner = (0..start.len())
            .find(|&i| at(i).distance(ends[0].0) < 1e-9)
            .unwrap();
        let uses = vertex::vertexuses(&b, vertices[corner]).unwrap();
        for &vu in &uses {
            vertexuse::calc_vertex_face_gap(&kernel, &mut b, vu, false, true).unwrap();
        }
        let stored = |b: &Brep| {
            uses.iter()
                .filter(|&&vu| b.vertexuse(vu).unwrap().vertex_face_gap.is_init())
                .count()
        };
        assert!(stored(&b) > 0);

        move_to_middle_line(&mut kernel, &mut b, &[], &ends, 10.0, &mut notifications).unwrap();
        assert_eq!(points(&b), start, "no face next to the strip");
        assert!(stored(&b) > 0);

        let faces = bp1::faces(&b, None).unwrap();
        move_to_middle_line(&mut kernel, &mut b, &faces, &ends, 10.0, &mut notifications).unwrap();
        for (i, p) in points(&b).into_iter().enumerate() {
            let want = if at(i).z > 9.0 {
                Point3::new(at(i).x, 0.5, 10.0)
            } else {
                at(i)
            };
            assert!(p.distance(want) < 1e-9, "{p:?} for {want:?}");
        }
        assert_eq!(stored(&b), 0);
    }

    fn mapped_gap() -> (
        OffsetExecutive,
        Brep,
        Brep,
        FaceId,
        EdgeuseId,
        FaceId,
        EdgeId,
    ) {
        let mut original = Brep::new();
        let shell = original.add_shell().unwrap();
        original.add_face(shell).unwrap();
        let input_face = original.add_face(shell).unwrap();
        let input_faceuse = original
            .add_faceuse_record(Faceuse {
                face: Some(input_face),
                ..Faceuse::default()
            })
            .unwrap();
        let vertex = original.add_vertex(Vec3::ZERO).unwrap();
        original.add_edge(vertex, vertex).unwrap();
        let input_edge = original.add_edge(vertex, vertex).unwrap();
        original.add_edgeuse_record(Edgeuse::default()).unwrap();
        let input_edgeuse = original
            .add_edgeuse_record(Edgeuse {
                edge: Some(input_edge),
                ..Edgeuse::default()
            })
            .unwrap();

        let mut offset = Brep::new();
        let shell = offset.add_shell().unwrap();
        let face = offset.add_face(shell).unwrap();
        let vertex = offset.add_vertex(Vec3::ZERO).unwrap();
        let edge = offset.add_edge(vertex, vertex).unwrap();
        let first = offset
            .add_edgeuse_record(Edgeuse {
                edge: Some(edge),
                owner: EdgeuseOwner::Shell(Some(shell)),
                ..Edgeuse::default()
            })
            .unwrap();
        let mate = offset
            .add_edgeuse_record(Edgeuse {
                edge: Some(edge),
                owner: EdgeuseOwner::Shell(Some(shell)),
                ..Edgeuse::default()
            })
            .unwrap();
        offset.edge_mut(edge).unwrap().edgeuses = vec![first, mate];
        // Input and intermediate ids deliberately differ, so copying the intermediate
        // entity into Site fails the regression.
        assert_ne!(face, input_face);
        assert_ne!(edge, input_edge);
        assert_ne!(first, input_edgeuse);
        let mut executive =
            OffsetExecutive::new(OffsetOperation::SolidOffset, 1.0, original.tolerance());
        executive.relate_faceuse(input_faceuse, face);
        executive.relate_edgeuses(input_edgeuse, first);
        (
            executive, original, offset, face, first, input_face, input_edge,
        )
    }

    /// In a local operation, the gap search never reads an offset face whose source keeps its
    /// surface and every edge and vertex: its loops are the input's own and have no gap
    /// (#27064). Here the face has no face use, which the search reports for a face it reads;
    /// a kept one is passed over.
    #[test]
    fn the_gap_search_passes_over_kept_faces() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::object::ObjectRef;
        use crate::topology::{FaceuseId, RegionId};

        let mut kernel = Kernel::default();
        let original = Brep::new();
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let face = b.add_face(shell).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let dummy = ObjectRef {
            key: ObjectKey(1),
            type_code: 0,
        };
        let key_of = |_: EntityRef| dummy;
        let curve_ref = |_: EdgeId, _: i64| dummy;
        let source_lists = |_: bool, _: RegionId| [dummy, dummy];
        let mut notifications = OffsetNotifications {
            records: &mut records,
            attributes: &mut attributes,
            original_key_of: &key_of,
            result_key_of: &key_of,
            original_curve_ref: &curve_ref,
            result_curve_ref: &curve_ref,
            boolean_source_lists: &source_lists,
            result_brep: dummy,
            merge_identities: None,
        };
        let source_fu = FaceuseId::from_index(0);
        let mut exec = OffsetExecutive::new(OffsetOperation::LocalOperation, 0.0, 1.0e-6);
        exec.relate_faceuse(source_fu, face);
        let mut search = |exec: &mut OffsetExecutive, b: &mut Brep| {
            let (mut closed, mut segments) = (Vec::new(), Vec::new());
            let r = exec.close_gaps_of_faces(
                &mut kernel,
                &original,
                b,
                1.0e-6,
                &mut notifications,
                &mut closed,
                &mut segments,
            );
            (r, closed.len(), segments.len())
        };
        // a face that is not kept is read
        assert!(search(&mut exec, &mut b).0.is_err());
        exec.kept_faceuses.insert(source_fu);
        assert_eq!(search(&mut exec, &mut b), (Ok(()), 0, 0));
    }

    /// A gap the search cannot close is a defect of the search (the gaps are in the offset
    /// loops the kernel built), naming the input's face and its numbers, with the status
    /// (`SM_ERR`) of the stage failure it replaced and where the search stood; a reviewed
    /// defect of the search keeps the same status and site.
    #[test]
    fn a_gap_the_search_cannot_close_is_a_defect_with_its_numbers_and_status() {
        let (executive, original, offset, face, edgeuse, input_face, input_edge) = mapped_gap();
        let point = Point3::new(1.0, 2.0, 3.0);
        let site = executive.gap_site(&original, &offset, face, Some(edgeuse), Some(point));
        let ambiguous = OffsetFailure::LoopGapEndsAmbiguous {
            face: executive.original_face(&original, face),
            end_distance: 2e-5,
            start_distance: 3e-5,
            tolerance: 1e-4,
        };
        let e = gap_failure(ambiguous, site);
        assert_eq!(e.offset_failure(), Some(&ambiguous));
        assert_eq!(e.kind(), crate::error::ErrorKind::StageFailed);
        assert!(e.is_defect());
        assert!(!e.is_refusal());
        assert_eq!(e.entity(), Some(EntityRef::Face(input_face)));
        assert_eq!(
            e.to_string(),
            format!(
                "{OP}: stage_failed: a gap in an offset face's loop has no one end at the vertex \
                 its edges share: its ends are 2e-5 and 3e-5 from it, against 1e-4 \
                 (face {}) at {}",
                input_face.index(),
                e.site().unwrap()
            )
        );
        let defect = gap_failure(OffsetFailure::Defect { why: "x" }, site);
        assert!(defect.is_defect());
        // the search's other named failures are defects too (#21059)
        for other in [
            OffsetFailure::LoopGapPassLimit {
                face: executive.original_face(&original, face),
                limit: MAX_GAP_PASSES,
            },
            OffsetFailure::SplitAtEdgeEnd {
                face: executive.original_face(&original, face),
                vertex_tolerance: 1e-5,
            },
        ] {
            let other = gap_failure(other, site);
            assert_eq!(other.kind(), crate::error::ErrorKind::StageFailed);
            assert!(other.is_defect() && !other.is_refusal(), "{other}");
            assert_eq!(other.upstream_status(), Some(crate::error::SM_ERR));
        }
        for failure in [&e, &defect] {
            assert_eq!(failure.operation(), OP);
            assert_eq!(failure.upstream_status(), Some(crate::error::SM_ERR));
            assert!(failure.is_status_answer());
            let site = failure.site().unwrap();
            assert_eq!(site.edge.map(TargetEdge::id), Some(input_edge));
            assert_eq!(site.face.map(TargetFace::id), Some(input_face));
            assert_eq!(site.at, Some(point));
        }
    }

    /// Review of #26541 (CodeRabbit): the limit bounds the passes that close something. A
    /// face that closes in exactly `MAX_GAP_PASSES` passes needs one more pass, to see that
    /// nothing is left, and that pass is not refused; only a pass past it that closes
    /// something again is.
    #[test]
    fn a_face_closed_in_the_last_allowed_pass_is_not_refused_for_the_pass_that_checks_it() {
        assert!(
            !gap_passes_exceeded(MAX_GAP_PASSES),
            "the last closing pass"
        );
        assert!(
            !gap_passes_exceeded(MAX_GAP_PASSES + 1),
            "the pass that finds nothing left"
        );
        assert!(gap_passes_exceeded(MAX_GAP_PASSES + 2));
    }

    #[test]
    fn a_gap_failure_maps_an_edgeuse_mate_to_the_input_edge() {
        let (mut executive, original, offset, face, edgeuse, _, input_edge) = mapped_gap();
        let source = executive.edgeuse_to_edgeuses.firsts(edgeuse)[0];
        executive
            .edgeuse_to_edgeuses
            .remove_pair(source, edgeuse)
            .unwrap();
        let mate = required_mate(&offset, edgeuse).unwrap();
        executive.relate_edgeuses(source, mate);
        let site = executive.gap_site(&original, &offset, face, Some(edgeuse), None);
        assert_eq!(site.edge.map(TargetEdge::id), Some(input_edge));
    }

    #[test]
    fn a_gap_failure_never_guesses_among_input_entities() {
        let (mut executive, mut original, offset, face, edgeuse, _, _) = mapped_gap();
        let shell = original.add_shell().unwrap();
        let other_face = original.add_face(shell).unwrap();
        let other_faceuse = original
            .add_faceuse_record(Faceuse {
                face: Some(other_face),
                ..Faceuse::default()
            })
            .unwrap();
        executive.relate_faceuse(other_faceuse, face);
        let vertex = original.add_vertex(Vec3::ZERO).unwrap();
        let other_edge = original.add_edge(vertex, vertex).unwrap();
        let other_edgeuse = original
            .add_edgeuse_record(Edgeuse {
                edge: Some(other_edge),
                ..Edgeuse::default()
            })
            .unwrap();
        executive.relate_edgeuses(other_edgeuse, edgeuse);
        let point = Point3::new(1.0, 2.0, 3.0);
        let site = executive.gap_site(&original, &offset, face, Some(edgeuse), Some(point));
        assert!(site.edge.is_none());
        assert!(site.face.is_none());
        assert_eq!(site.at, Some(point));
    }

    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};

    /// A non-rational 3D B-spline of degree `p` through control points `points` on `knots`.
    fn spline(points: &[[f64; 3]], p: usize, knots: &[f64]) -> BSplineCurve {
        let pw = points
            .iter()
            .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
            .collect();
        BSplineCurve::from_nurb(NurbCurve::new(pw, p, knots.to_vec()).unwrap(), 3, false)
    }

    /// The surface `z = q(x)`, `q(x) = x (x - 1/4) (x - 1/2) (x - 3/4) (x - 1)`, extruded
    /// along y over `[0, 1] x [-1, 1]`: one Bézier patch of degree 5 by 1, its control points'
    /// heights `q`'s Bernstein coefficients `b_i = Σ_(j <= i) C(i, j) / C(5, j) a_j`.
    fn quintic_extrusion() -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::srf_basic::Surface as NurbSurface;
        // q's power coefficients a_0..a_5, from its roots
        let mut a = vec![1.0_f64];
        for r in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut next = vec![0.0; a.len() + 1];
            for (j, &c) in a.iter().enumerate() {
                next[j + 1] += c;
                next[j] -= r * c;
            }
            a = next;
        }
        let choose = |n: usize, k: usize| -> f64 {
            (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
        };
        let net: Vec<Vec<CPoint>> = (0..=5)
            .map(|i| {
                let b: f64 = (0..=i).map(|j| choose(i, j) / choose(5, j) * a[j]).sum();
                [-1.0, 1.0]
                    .iter()
                    .map(|&y| CPoint::new(i as f64 / 5.0, y, b, NOW))
                    .collect()
            })
            .collect();
        let nurb = NurbSurface::new(
            net,
            5,
            1,
            vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// Review r4674266684: the straight bridge along `z = 0` from `x = 0` to `x = 1` meets
    /// the quintic extrusion at both ends and at all three probes (its quarters, roots of
    /// `q`), yet leaves it between them by up to about `|q(0.1)| = 0.0035`: it is not on the
    /// surface. A chord along the extrusion's ruling at a root, and a chord in a plane, are.
    #[test]
    fn a_chord_on_a_surface_at_its_probes_only_is_not_a_straight_bridge() {
        let k = Kernel::default();
        let tol = 1.0e-3;
        let surface = quintic_extrusion();
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let chord = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
        )
        .unwrap();
        // every probe is on the surface: the probes alone took this chord
        for x in [0.25, 0.5, 0.75] {
            let sols = global_point_solve_starts(
                &k,
                &surface,
                &domain,
                SolverOperation::Minimize,
                Point3::new(x, 0.0, 0.0),
                tol,
                SolutionRequested::Single,
            )
            .unwrap();
            assert!(
                sols[0].solution_value <= 1.0e-9,
                "{x}: {}",
                sols[0].solution_value
            );
        }
        assert!(!chord_on_surface(&k, &surface, &domain, &chord, tol, false).unwrap());

        let ruling = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.5, -0.5, 0.0),
            Point3::new(0.5, 0.5, 0.0),
        )
        .unwrap();
        assert!(chord_on_surface(&k, &surface, &domain, &ruling, tol, false).unwrap());

        let mut plane = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_points(Point2::new(-2.0, -2.0), Point2::new(2.0, 2.0)),
        );
        plane.make_nurb().unwrap();
        let plane = Surface::from(plane);
        let plane_domain = plane.natural_uv_domain_with_nurb(&k).unwrap();
        assert!(chord_on_surface(&k, &plane, &plane_domain, &chord, tol, false).unwrap());
    }

    /// Review r4674266697: of a plane's sections through both ends, one held by the plane
    /// and one whose piece leaves it, the held one is the bridge in either order; two held
    /// pieces leave it ambiguous.
    #[test]
    fn a_section_the_plane_does_not_hold_never_makes_the_bridge_ambiguous() {
        let k = Kernel::default();
        let tol = 1.0e-4;
        let ends = [Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)];
        let off = |p: Point3| p.z.abs();
        let held = Curve::from(spline(
            &[[-0.5, 0.0, 0.0], [1.5, 0.0, 0.0]],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        ));
        // through both ends, bowing up off the plane between them
        let leaving = Curve::from(spline(
            &[
                [-0.5, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.5, 0.0, 0.5],
                [1.0, 0.0, 0.0],
                [1.5, 0.0, 0.0],
            ],
            1,
            &[0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0],
        ));
        let other_held = Curve::from(spline(
            &[[-1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        ));
        for curves in [
            vec![held.clone(), leaving.clone()],
            vec![leaving.clone(), held.clone()],
        ] {
            let Held::One(piece) = held_section(&k, &curves, ends, &off, tol).unwrap() else {
                panic!("the held section is the bridge");
            };
            let ivl = piece.natural_interval();
            assert!(piece.evaluate_point(ivl.min()).unwrap().distance(ends[0]) <= tol);
            assert!(piece.evaluate_point(ivl.max()).unwrap().distance(ends[1]) <= tol);
        }
        assert!(matches!(
            held_section(&k, std::slice::from_ref(&leaving), ends, &off, tol).unwrap(),
            Held::None
        ));
        assert!(matches!(
            held_section(&k, &[held, leaving, other_held], ends, &off, tol).unwrap(),
            Held::Two
        ));
    }

    /// Review r4674266691: only the typed empty result passes a plane over; any other
    /// failure of the intersection is no "no section".
    #[test]
    fn only_an_empty_intersection_is_no_section() {
        let op = "test";
        assert!(is_no_section(&SolidError::intersect(
            op,
            IntersectFailure::NoIntersection
        )));
        assert!(!is_no_section(&SolidError::intersect(
            op,
            IntersectFailure::UvPolygonNotInDomain
        )));
        assert!(!is_no_section(&SolidError::invalid_input(
            op,
            "not an intersection"
        )));
    }

    /// Review r4674266706: a curved gap segment is bordered by an edge with the same ends
    /// only where the edge's curve runs along it (here the same arc, run the other way); a
    /// straight edge between the same ends, 0.1 from the arc's middle, is no border.
    #[test]
    fn a_curved_segment_is_bordered_only_by_an_edge_along_it() {
        let tol = 1.0e-4;
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let arc = spline(
            &[[0.0, 0.0, 0.0], [0.5, 0.2, 0.0], [1.0, 0.0, 0.0]],
            2,
            &knots,
        );
        let back = spline(
            &[[1.0, 0.0, 0.0], [0.5, 0.2, 0.0], [0.0, 0.0, 0.0]],
            2,
            &knots,
        );
        let chord = spline(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        );
        let mut b = Brep::new();
        let v0 = b.add_vertex(Vec3::new(0.0, 0.0, 0.0)).unwrap();
        let v1 = b.add_vertex(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let mut edge_of = |c: BSplineCurve| {
            let e = b.add_edge(v1, v0).unwrap();
            let rec = b.edge_mut(e).unwrap();
            rec.interval = c.natural_interval();
            rec.curve = Some(Curve::from(c));
            e
        };
        let (along, across) = (edge_of(back), edge_of(chord));
        assert!(curved_side_coincides(&b, along, &arc, tol).unwrap());
        assert!(!curved_side_coincides(&b, across, &arc, tol).unwrap());
    }

    /// Review r4674266724: an arc from `(0, 0)` to `(2, 0)` through height 1 (a parabola,
    /// control point `(1, 2)`), closed back along its chord, bounds `4/3` (two thirds of base
    /// times height), though its corners are collinear. A polyline's part is Newell's sum.
    #[test]
    fn a_curved_side_bounds_area_its_corners_do_not() {
        let origin = Point3::new(0.0, 0.0, 0.0);
        let arc = spline(
            &[[0.0, 0.0, 0.0], [1.0, 2.0, 0.0], [2.0, 0.0, 0.0]],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let part = curved_area_vector(origin, &arc).unwrap().unwrap();
        // the arc runs clockwise about +z, and the chord back through the origin adds nothing
        assert!((part.twice_area - Vec3::new(0.0, 0.0, -8.0 / 3.0)).length() <= 1.0e-14);
        assert!(
            part.rounding > 0.0 && part.rounding < 1.0e-12,
            "{}",
            part.rounding
        );
        assert!(part.length >= 2.0 * 5.0_f64.sqrt() - 1.0e-12);
        let polyline = spline(
            &[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]],
            1,
            &[0.0, 0.0, 0.5, 1.0, 1.0],
        );
        let part = curved_area_vector(origin, &polyline).unwrap().unwrap();
        assert!((part.twice_area - Vec3::new(0.0, 0.0, -2.0)).length() <= 1.0e-14);
    }

    /// Review r4712105664: an edge closed on both its sides is one original edge closed from
    /// both faces along it. Two offset faces whose original faces share two edges, each
    /// closing a different one, closed no edge between them; closing the same one, they did.
    #[test]
    fn a_closure_is_matched_across_only_by_its_own_original_edge() {
        let mut original = Brep::new();
        let shell = original.add_shell().unwrap();
        let (fa, fb) = (
            original.add_face(shell).unwrap(),
            original.add_face(shell).unwrap(),
        );
        let v = original.add_vertex(Vec3::ZERO).unwrap();
        let (e1, e2) = (
            original.add_edge(v, v).unwrap(),
            original.add_edge(v, v).unwrap(),
        );
        let mut offset = Brep::new();
        let shell = offset.add_shell().unwrap();
        let (oa, ob) = (
            offset.add_face(shell).unwrap(),
            offset.add_face(shell).unwrap(),
        );
        let original_of = |f: FaceId| -> Result<Option<FaceId>> {
            Ok([(oa, fa), (ob, fb)]
                .into_iter()
                .find_map(|(o, f0)| (o == f).then_some(f0)))
        };
        let same = [(oa, Some((e1, fb))), (ob, Some((e1, fa)))];
        let got = closed_back_across(&same, oa, (e1, fb), fa, original_of).unwrap();
        assert_eq!(
            got,
            Some(ob),
            "the same original edge closed from both sides"
        );
        let different = [(oa, Some((e1, fb))), (ob, Some((e2, fa)))];
        let got = closed_back_across(&different, oa, (e1, fb), fa, original_of).unwrap();
        assert_eq!(got, None, "two original edges, each closed from one side");
    }

    /// The plane curve `(t, y(t), 0)` on `[0, 1]` as one Bézier curve of `y`'s degree, `y`
    /// given by its power coefficients `a_0..a_n` (`n >= 1`): control points
    /// `(i / n, Σ_(j <= i) C(i, j) / C(n, j) a_j, 0)`.
    fn plane_bezier(a: &[f64]) -> BSplineCurve {
        let n = a.len() - 1;
        let choose = |n: usize, k: usize| -> f64 {
            (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
        };
        let points: Vec<[f64; 3]> = (0..=n)
            .map(|i| {
                let y = (0..=i).map(|j| choose(i, j) / choose(n, j) * a[j]).sum();
                [i as f64 / n as f64, y, 0.0]
            })
            .collect();
        let knots: Vec<f64> = [0.0, 1.0]
            .iter()
            .flat_map(|&k| std::iter::repeat_n(k, n + 1))
            .collect();
        spline(&points, n, &knots)
    }

    /// The power coefficients of the product of the polynomials `factors` (each by its power
    /// coefficients).
    fn product(factors: &[Vec<f64>]) -> Vec<f64> {
        factors.iter().fold(vec![1.0], |acc, f| {
            let mut out = vec![0.0; acc.len() + f.len() - 1];
            for (i, &x) in acc.iter().enumerate() {
                for (j, &y) in f.iter().enumerate() {
                    out[i + j] += x * y;
                }
            }
            out
        })
    }

    /// Review r4712105683: straightness is certified over the whole curve, not at samples.
    /// With `q(t) = t (t - 1/4) (t - 1/2) (t - 3/4) (t - 1)`, `(t, 256 q, 0)` meets the chord at
    /// the quarters and `(t, 10^4 q^2, 0)` does too, tangent to it there, yet both leave it
    /// between (by about `0.82` and `0.10` at `t = 1/8`): neither is squeezed. A degree 1
    /// line and a cubic with collinear, unevenly spaced control points are straight.
    #[test]
    fn a_curve_bending_between_samples_is_not_squeezed() {
        let tol = 1.0e-6;
        let q: Vec<Vec<f64>> = [0.0, 0.25, 0.5, 0.75, 1.0]
            .iter()
            .map(|&r| vec![-r, 1.0])
            .collect();
        // `scale q^power`
        let scaled = |scale: f64, power: usize| {
            let mut factors = vec![vec![scale]];
            for _ in 0..power {
                factors.extend(q.iter().cloned());
            }
            product(&factors)
        };
        for (name, a, bulge) in [
            ("256 q", scaled(256.0, 1), 0.82),
            ("1e4 q^2", scaled(1.0e4, 2), 0.10),
        ] {
            let c = plane_bezier(&a);
            let y = c.evaluate_point(0.125).unwrap().y;
            assert!((y.abs() - bulge).abs() < 0.01, "{name}: {y} at t = 1/8");
            let straight = squeezes_to_its_vertex(&Curve::from(c), tol).unwrap();
            assert!(!straight, "{name} bends between its samples");
        }
        let line = spline(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        );
        let cubic = spline(
            &[
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.7, 0.0, 0.0],
                [1.0, 0.0, 0.0],
            ],
            3,
            &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        );
        for (name, c) in [("line", line), ("collinear cubic", cubic)] {
            let straight = squeezes_to_its_vertex(&Curve::from(c), tol).unwrap();
            assert!(straight, "a {name} is straight");
        }
    }

    /// Review r4712105664: an edge whose vertices met is squeezed out only where it is
    /// straight; an arc between the same ends can still bound the face.
    #[test]
    fn only_a_straight_edge_is_squeezed_into_its_vertex() {
        let tol = 1.0e-6;
        let arc = spline(
            &[[0.0, 0.0, 0.0], [0.5, 0.2, 0.0], [1.0, 0.0, 0.0]],
            2,
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        );
        let chord = spline(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]],
            1,
            &[0.0, 0.0, 1.0, 1.0],
        );
        assert!(!squeezes_to_its_vertex(&Curve::from(arc), tol).unwrap());
        assert!(squeezes_to_its_vertex(&Curve::from(chord), tol).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
