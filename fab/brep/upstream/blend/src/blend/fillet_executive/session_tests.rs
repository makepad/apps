
    use super::*;
    use crate::blend::fillet_geom::p1::{FilStatus, FilletErrorType};
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::geom::tol::USE_DEFAULT;
    use crate::math::det;
    use crate::math::Point3;
    use crate::topology::brep::p2::ArenaNotifyState;
    use crate::topology::brep::p8::{create_planar_face_with_3d_curves, FaceBuildEnv};
    use crate::topology::loopuse;
    use crate::topology::topology_traverser::Marks;

    /// #22590: the band check boxes an edge round its own part of its curve, not round the
    /// whole curve. The 426 rim edges a loft left on one spline of many spans each had the
    /// 538 mm box of the whole rim, so the check pruned none of their pairs and a round of the
    /// rim did not finish in 25 minutes. An edge on a sixteenth of a circle of radius 100 and
    /// one on a tenth of a 100 mm line: each box holds its part and is far smaller than the
    /// curve's.
    #[test]
    fn the_band_check_boxes_an_edge_round_its_own_part_of_a_long_curve() {
        use crate::primitive::api_curves::{create_circle, create_line_segment};
        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        let circle = Curve::from(create_circle(Point3::new(0.0, 0.0, 0.0), 100.0).unwrap());
        let line = Curve::from(
            create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(100.0, 0.0, 0.0)).unwrap(),
        );
        for (curve, from, to) in [(&circle, 0.30, 0.3625), (&line, 0.45, 0.55)] {
            let all = curve.natural_interval();
            let part =
                crate::geom::extent1d::Extent1d::from_min_max(all.evaluate(from), all.evaluate(to));
            let whole = control_hull_box(curve).unwrap().size().length();
            let own = edge_hull_box(&k, curve, &part).unwrap();
            for s in 0..=32 {
                let p = curve
                    .evaluate_point(&k, part.evaluate(f64::from(s) / 32.0))
                    .unwrap();
                assert!(own.contains_point(p, 1e-9), "{p:?} outside {own:?}");
            }
            let size = own.size().length();
            assert!(
                size < 0.5 * whole,
                "the edge's box {size} against the curve's {whole}"
            );
        }
    }

    /// The reported rim size, on one shared multi-span spline. Count box candidates,
    /// rather than elapsed time: giving every edge the whole curve's hull retains all
    /// 426² ordered pairs. Local span hulls must discard at least nine tenths of them.
    #[test]
    fn a_426_span_rims_edge_boxes_prune_distant_pairs() {
        use crate::geom::extent1d::Extent1d;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::CPoint;

        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        let spans = 426_u32;
        // A clamped cubic with 429 control points has 426 nonzero knot spans.
        // Its control polygon follows a radius-269 ring (538 mm overall).
        let points: Vec<CPoint> = (0..=spans + 2)
            .map(|i| {
                let a = 2.0 * std::f64::consts::PI * f64::from(i) / f64::from(spans + 2);
                CPoint::new(269.0 * det::cos(a), 269.0 * det::sin(a), 0.0, 1.0)
            })
            .collect();
        let mut knots = vec![0.0; 4];
        knots.extend((1..spans).map(f64::from));
        knots.extend([f64::from(spans); 4]);
        let curve = Curve::from(
            BSplineCurve::from_data(3, points.len() - 1, knots.len() - 1, 3, &points, &knots)
                .unwrap(),
        );
        let boxes: Vec<_> = (0..spans)
            .map(|i| {
                let interval = Extent1d::from_min_max(f64::from(i), f64::from(i + 1));
                let bounds = edge_hull_box(&k, &curve, &interval).unwrap();
                for j in 0..=4 {
                    let p = curve
                        .evaluate_point(&k, interval.evaluate(f64::from(j) / 4.0))
                        .unwrap();
                    assert!(bounds.contains_point(p, 1e-9));
                }
                bounds
            })
            .collect();
        let candidates = boxes
            .iter()
            .flat_map(|a| boxes.iter().map(move |b| (a, b)))
            .filter(|(a, b)| !a.are_disjoint(b, 0.0))
            .count();
        // Each cubic span lies in four neighbouring control points' hull. Even
        // including the spans at its knot endpoints, that angular footprint is
        // below 0.1 radians; distant portions of the ring have disjoint boxes.
        assert!(
            candidates < boxes.len() * boxes.len() / 10,
            "{candidates} candidates"
        );
    }

    /// The per-rail band reach bound stays close to the true band width (instead of the whole
    /// edge diagonal) while remaining a guaranteed upper bound on every point of the rail and
    /// on both endpoints of the edge.
    #[test]
    fn the_band_reach_bound_tracks_band_width_not_edge_length() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::CPoint;
        use crate::primitive::api_curves::create_line_segment;
        let k = Kernel::new(&crate::kernel::KernelOptions::default());
        // A 100 mm straight edge paired with a rail offset 1.5 mm off it.
        let line_edge = Curve::from(
            create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(100.0, 0.0, 0.0)).unwrap(),
        );
        let line_rail = Curve::from(
            create_line_segment(Point3::new(0.0, 1.5, 0.0), Point3::new(100.0, 1.5, 0.0)).unwrap(),
        );
        let le_ivl = line_edge.natural_interval();
        let lr_ivl = line_rail.natural_interval();
        let le_ends = [
            line_edge.evaluate_point(&k, le_ivl.min()).unwrap(),
            line_edge.evaluate_point(&k, le_ivl.max()).unwrap(),
        ];
        let (line_reach, line_w_end) = band_reach_bound(
            &k, &line_rail, &lr_ivl, &lr_ivl, &line_edge, &le_ivl, le_ends,
        )
        .unwrap();
        let exact_line_reach = std::f64::consts::SQRT_2 * 1.5;
        assert!(
            line_reach > exact_line_reach && line_reach < exact_line_reach + 1.0e-7,
            "line reach {line_reach} must tightly exceed sqrt(2) * 1.5 mm ({exact_line_reach})"
        );
        for (i, &w) in line_w_end.iter().enumerate() {
            assert!(
                w > 1.5 && w < 1.5 + 1.0e-7,
                "line w_end[{i}] = {w} must tightly exceed 1.5 mm"
            );
        }

        // A 100 mm multi-span cubic B-spline rail offset 1.5 mm from a curved edge: each
        // span's convex hull is only a few mm wide, so the guaranteed upper bound tracks the
        // band width (~5-15 mm) instead of the ~100 mm diagonal of the whole edge+rail box.
        let make_spline = |r: f64| -> Curve {
            let n = 16usize;
            let pts: Vec<CPoint> = (0..=n)
                .map(|i| {
                    let t =
                        f64::from(u32::try_from(i).unwrap()) / f64::from(u32::try_from(n).unwrap());
                    let a = t * 1.5;
                    CPoint::new(r * det::cos(a), r * det::sin(a), 0.0, 1.0)
                })
                .collect();
            let mut knots = vec![0.0, 0.0, 0.0, 0.0];
            for i in 1..(n - 2) {
                knots.push(f64::from(u32::try_from(i).unwrap()));
            }
            let end = f64::from(u32::try_from(n - 2).unwrap());
            knots.extend([end, end, end, end]);
            Curve::from(
                BSplineCurve::from_data(3, pts.len() - 1, knots.len() - 1, 3, &pts, &knots)
                    .unwrap(),
            )
        };
        let outer = make_spline(100.0);
        let inner = make_spline(98.5);
        let o_ivl = outer.natural_interval();
        let i_ivl = inner.natural_interval();
        let o_ends = [
            outer.evaluate_point(&k, o_ivl.min()).unwrap(),
            outer.evaluate_point(&k, o_ivl.max()).unwrap(),
        ];
        let (reach, w_end) =
            band_reach_bound(&k, &inner, &i_ivl, &i_ivl, &outer, &o_ivl, o_ends).unwrap();
        let diag = edge_hull_box(&k, &outer, &o_ivl)
            .unwrap()
            .union(&band_hull_box(&k, &inner).unwrap())
            .size()
            .length();
        assert!(
            reach > exact_line_reach,
            "spline reach {reach} must exceed sqrt(2) * 1.5 mm ({exact_line_reach})"
        );
        assert!(
            reach < 0.25 * diag,
            "spline reach {reach} should be far tighter than diagonal {diag}"
        );
        assert!(
            w_end[0] > 1.5 && w_end[1] > 1.5,
            "spline w_end {w_end:?} must exceed 1.5 mm"
        );
    }

    /// Only the constant-radius solvers have fixed offsets an End's rail end can be solved
    /// with (#15906): a constant-distance solver solves its offset at each section and a
    /// variable-radius one takes it from its law.
    #[test]
    fn only_constant_radius_solvers_have_constant_offsets() {
        use crate::blend::fillet_standard_solver::p1::{
            CurveBasedFs, FilletLawKind, VariableRadiusFs,
        };
        let constant_distance = SolverObject::ConstantDistance(Box::new(ConstantDistanceFs {
            solver: FilletSolver::new(1e-6, 0.5, 0.03),
            distance: 2.0,
        }));
        assert_eq!(constant_distance.constant_offsets().unwrap(), None);
        let variable = SolverObject::VariableRadius(Box::new(VariableRadiusFs {
            curve_based: CurveBasedFs::new(1e-6, 0.5, 0.03),
            law: FilletLaw::new(FilletLawKind::Linear {
                start_radius: 1.0,
                end_radius: 2.0,
            }),
            law_orientation: false,
            law_interval: crate::geom::extent1d::Extent1d::from_min_max(0.0, 1.0),
        }));
        assert_eq!(variable.constant_offsets().unwrap(), None);
    }

    /// An empty edge list is the named cause `NoEdgesGiven`, a refusal of the input, with the
    /// status of the bare `SM_ERR_INVALID_INPUT` it replaced (#13790), for every prepare that
    /// checks it.
    #[test]
    fn an_empty_edge_list_is_a_typed_invalid_value() {
        let mut k = Kernel::default();
        let mut body = pentagonal_pyramid(&mut k);
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        let errors = [
            session
                .prepare_constant_radius_edges(&mut k, &[], 0.5, 1, 1, 1.0)
                .unwrap_err(),
            session
                .prepare_per_edge_constant_radius(&mut k, &[], &[], &[], 1, 1.0)
                .unwrap_err(),
        ];
        for e in errors {
            assert_eq!(
                e.blend_failure(),
                Some(&crate::error::blend::BlendFailure::NoEdgesGiven),
                "{e:?}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
            assert_eq!(
                e.upstream_status(),
                Some(crate::error::SM_ERR_INVALID_INPUT)
            );
            assert_eq!(e.operation(), OP);
            assert_eq!(e.entity(), None);
        }
    }

    /// A pentagonal pyramid: its apex has five edges, so filleting three of them is a
    /// corner `SmFilletCorner::Create` has no type for (three of five, not the 3x2 or
    /// 4x3 cases).
    fn pentagonal_pyramid(k: &mut Kernel) -> Brep {
        let mut brep = crate::topology::brep::p3::new_brep(k, USE_DEFAULT, USE_DEFAULT).unwrap();
        let region = brep.infinite_region();
        let mut state = ArenaNotifyState::new(&brep);
        let mut env = state.env(None);
        let mut marks = Marks::default();
        let this_face = |face: FaceId| loopuse::notify_ref(EntityRef::Face(face));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &this_face,
        };
        let base: Vec<Point3> = (0..5)
            .map(|ii| {
                let angle = std::f64::consts::TAU * f64::from(ii) / 5.0;
                Point3::new(10.0 * det::cos(angle), 10.0 * det::sin(angle), 0.0)
            })
            .collect();
        let apex = Point3::new(0.0, 0.0, 15.0);
        let line =
            |a: Point3, b: Point3| Curve::from(Line::create_line_segment(3, a, b, None).unwrap());

        let mut base_curves = Vec::new();
        for ii in 0..base.len() {
            base_curves.push(line(base[ii], base[(ii + 1) % base.len()]));
        }
        create_planar_face_with_3d_curves(k, &mut brep, region, &base_curves, 1.0e-5, &mut fenv)
            .unwrap();
        for ii in 0..base.len() {
            let p0 = base[ii];
            let p1 = base[(ii + 1) % base.len()];
            let side = vec![line(p0, p1), line(p1, apex), line(apex, p0)];
            create_planar_face_with_3d_curves(k, &mut brep, region, &side, 1.0e-5, &mut fenv)
                .unwrap();
        }
        crate::topology::brep::p5::stitch_and_orient(
            k,
            &mut brep,
            &crate::topology::brep::p5::StitchAndOrientOptions::default(),
        )
        .unwrap();
        brep.refresh_cached_topology();
        brep
    }

    #[test]
    fn create_corners_notes_the_unsupported_vertex() {
        let mut k = Kernel::default();
        let mut body = pentagonal_pyramid(&mut k);
        let apex = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .find(|vertex| crate::topology::vertex::point(&body, *vertex).unwrap().z > 1.0)
            .unwrap();
        let side_edges = crate::topology::brep::p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|edge| {
                crate::topology::edge::vertices(&body, *edge, None)
                    .unwrap()
                    .iter()
                    .flatten()
                    .any(|vertex| *vertex == apex)
            })
            .collect::<Vec<_>>();
        assert_eq!(side_edges.len(), 5);
        let apex_point = crate::topology::vertex::point(&body, apex).unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &side_edges[..3], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        // The three base corners are made; the apex keeps its pending entry.
        assert_eq!(session.fillet_corners().unwrap().len(), 3);
        let error = session.error_info();
        assert_eq!(error.code, FilletErrorType::CornerUnsupported as i32);
        assert_eq!(error.status, FilStatus::Failure as i32);
        assert_eq!(error.comment, "Corner case not implemented");
        assert_eq!(
            error.vertex,
            Some(FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Vertex(apex)
            ))
        );
        assert_eq!(error.location, Some(apex_point));
    }

    #[test]
    fn do_fillet_keeps_the_missing_corner_note_through_the_later_failure() {
        let mut k = Kernel::default();
        let mut body = pentagonal_pyramid(&mut k);
        let apex = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .find(|vertex| crate::topology::vertex::point(&body, *vertex).unwrap().z > 1.0)
            .unwrap();
        let side_edges = crate::topology::brep::p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|edge| {
                crate::topology::edge::vertices(&body, *edge, None)
                    .unwrap()
                    .iter()
                    .flatten()
                    .any(|vertex| *vertex == apex)
            })
            .collect::<Vec<_>>();
        let apex_point = crate::topology::vertex::point(&body, apex).unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &side_edges[..3], 0.5, 1, 1, 1.0)
            .unwrap();
        let result = session.do_fillet(&mut k);
        // The later stage's own failure is returned.
        assert_eq!(
            result.as_ref().err().and_then(SolidError::upstream_status),
            Some(1001),
            "{result:?}"
        );
        let error = session.error_info();
        assert_eq!(error.code, FilletErrorType::CornerUnsupported as i32);
        assert_eq!(error.status, FilStatus::Failure as i32);
        assert_eq!(error.comment, "Corner case not implemented");
        assert_eq!(
            error.vertex,
            Some(FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Vertex(apex)
            ))
        );
        assert_eq!(error.location, Some(apex_point));
    }

    /// A missing-corner note left on the session before `do_fillet` is not this call's:
    /// a later failure of a fillet with no unsupported corner reports exactly the error
    /// info it reports without the stale note. The case's failure is not a no-room
    /// refusal, so the snapshot of the note (not the no-room guard) is what keeps the
    /// stale note out: a constant-distance blend, which rolls no ball, so a trace with no
    /// point to start from is not judged as a round off its faces (#18506).
    #[test]
    fn do_fillet_does_not_keep_a_stale_missing_corner_note() {
        let run = |stale: bool| {
            let mut k = Kernel::default();
            let mut body =
                crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                    .unwrap();
            let edge = crate::topology::brep::p1::edges(&body, None).unwrap()[0];
            let mut session = FilletSession::new(&mut k, &mut body).unwrap();
            session
                .prepare_per_edge_constant_distance(
                    &mut k,
                    &[edge],
                    &[STALE_CASE_RADIUS],
                    &[FilletSurfaceGeneratorType::Circular],
                    1,
                    1.0,
                )
                .unwrap();
            if stale {
                session.executive.error.code = FilletErrorType::CornerUnsupported as i32;
                session.executive.error.comment = "a stale note".into();
            }
            let result = session.do_fillet(&mut k);
            assert!(result.is_err(), "stale {stale}: {result:?}");
            let e = session.error_info();
            (e.code, e.comment.clone(), e.no_room, e.vertex)
        };
        let baseline = run(false);
        // the fillet surface computation failure (code 4): neither a no-room refusal nor
        // an unsupported corner
        assert_eq!(baseline.0, 4, "{baseline:?}");
        assert_eq!(baseline.2, None, "{baseline:?}");
        assert_eq!(run(true), baseline);
    }

    /// The distance of [`do_fillet_does_not_keep_a_stale_missing_corner_note`]'s blend on one
    /// edge of the unit cube: five times the faces, so the fillet surface fails (code 4,
    /// not a no-room refusal) and the edge has no corner to note.
    const STALE_CASE_RADIUS: f64 = 5.0;

    /// A round on an edge of a box larger than both faces beside it: the edge along x at
    /// y = z = 0 of a 4 x `w` x `h` box, between the face `w` wide and the face `h` tall. In
    /// each section square to the edge the ball of radius r touches each face at distance r
    /// from the edge, so at r 5 both contacts lie off both faces all along the edge, its trace
    /// finds no point to start from, and the round is refused as larger than its faces. A ball
    /// still touching a face at a point of its side edges touches it at most `w` (or `h`) from
    /// the edge: r = 1 on the 1 wide face, r = 2 on the 2 tall one, so no size above the lesser,
    /// less the fit margin (1000 x the edge's tolerance), may be named, whichever face is the
    /// narrow one (#18506). (Here the side edges lie in the box's end faces, so each such ball
    /// is centred at an end of the edge, which [`super::fit_size::ball_through`] does not count:
    /// the refusal may name no size.)
    #[test]
    fn a_round_off_both_its_faces_names_no_more_than_the_narrower_face_allows() {
        for (w, h) in [(1.0, 2.0), (2.0, 1.0)] {
            let mut k = Kernel::default();
            let mut body =
                crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 4.0, w, h)
                    .unwrap();
            let on_x_axis = |v: Option<VertexId>| {
                v.is_some_and(|v| {
                    let p = crate::topology::vertex::point(&body, v).unwrap();
                    p.y == 0.0 && p.z == 0.0
                })
            };
            let edge = crate::topology::brep::p1::edges(&body, None)
                .unwrap()
                .into_iter()
                .find(|e| {
                    crate::topology::edge::vertices(&body, *e, None)
                        .unwrap()
                        .iter()
                        .all(|&v| on_x_axis(v))
                })
                .unwrap();
            let margin = 1000.0 * crate::topology::edge::tolerance(&body, edge).unwrap();
            let mut session = FilletSession::new(&mut k, &mut body).unwrap();
            session
                .prepare_constant_radius_edges(&mut k, &[edge], 5.0, 1, 1, 1.0)
                .unwrap();
            let result = session.do_fillet(&mut k);
            assert!(result.is_err(), "{w} x {h}: {result:?}");
            let e = session.error_info();
            assert_eq!(e.code, FilletErrorType::NoRoom as i32, "{w} x {h}: {e:?}");
            assert_eq!(
                e.no_room,
                Some(crate::blend::fillet_executive::NoRoomReason::RailLeavesFace),
                "{w} x {h}"
            );
            let fit = session.fit_size().map(|f| f.size);
            assert!(
                fit.is_none_or(|f| f > 0.0 && f <= 1.0 - margin + 1e-9),
                "{w} x {h}: {fit:?}, margin {margin}"
            );
        }
    }

    /// What a fillet of the three edges at the unit cube's corner at the origin, rounded by
    /// 0.2, reports when `spoil` is done to its session once it is prepared: the returned
    /// error of `do_fillet`, the session's error info after it, and the corner's vertex and
    /// point.
    fn spoiled_cube_corner(
        spoil: impl FnOnce(&mut FilletSession<'_>, VertexId),
    ) -> (
        Result<()>,
        ErrorInfo<FilletObject>,
        Option<FilletObject>,
        Option<Point3>,
    ) {
        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let corner = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .find(|v| crate::topology::vertex::point(&body, *v).unwrap() == Point3::ZERO)
            .unwrap();
        let edges = crate::topology::brep::p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|e| {
                crate::topology::edge::vertices(&body, *e, None)
                    .unwrap()
                    .contains(&Some(corner))
            })
            .collect::<Vec<_>>();
        assert_eq!(edges.len(), 3);
        let at = crate::topology::vertex::point(&body, corner).ok();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &edges, 0.2, 1, 1, 1.0)
            .unwrap();
        spoil(&mut session, corner);
        let result = session.do_fillet(&mut k);
        let vertex = FilletObject::Topology(FilletBody::Target, EntityRef::Vertex(corner));
        (result, session.error_info().clone(), Some(vertex), at)
    }

    /// [`spoiled_cube_corner`] with the surface of one face at the corner taken away, so
    /// the classification of the corner fails where it tests the convexity of the corner's
    /// edges; with `set_back`, the corner is marked set back, which is no Ball, so the
    /// Ball's classification passes it by and the Setback's is the one that fails.
    fn cube_corner_with_a_face_without_surface(
        set_back: bool,
    ) -> (
        Result<()>,
        ErrorInfo<FilletObject>,
        Option<FilletObject>,
        Option<Point3>,
    ) {
        spoiled_cube_corner(|session, corner| {
            if set_back {
                session.add_set_back_vertex(corner);
            }
            let target = &mut *session.objects.target;
            let face = crate::topology::vertex::faces(target, corner).unwrap()[0];
            target.face_mut(face).unwrap().surface = None;
        })
    }

    /// The error the classification of [`cube_corner_with_a_face_without_surface`] fails
    /// with.
    fn face_without_surface() -> SolidError {
        SolidError::InvalidInput {
            operation: "topology::edgeuse::p3",
            reason: "EvaluateBinormal: face without surface",
        }
    }

    /// The note of the corner whose classification failed, as before (#19803): unsupported,
    /// a failure, the fork's comment, at the corner's vertex and point; and the filleting's
    /// own failure returned, its operation, status and cause unchanged.
    fn assert_noted_as_before(
        (result, error, vertex, at): &(
            Result<()>,
            ErrorInfo<FilletObject>,
            Option<FilletObject>,
            Option<Point3>,
        ),
    ) {
        assert_eq!(error.code, FilletErrorType::CornerUnsupported as i32);
        assert_eq!(error.status, FilStatus::Failure as i32);
        assert_eq!(error.comment, "Corner case not implemented");
        assert_eq!(error.vertex, *vertex);
        assert_eq!(error.location, *at);
        let e = result.as_ref().unwrap_err();
        assert_eq!(e.operation(), "blend::fillet_executive::session::finish");
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "{e:?}");
        // the stage's error here is not a record that can keep a cause, so the
        // classification's error is not chained onto it: the chain is as it was
        assert_eq!(e.cause(), Some(&face_without_surface()), "{e:?}");
    }

    #[test]
    fn a_failed_ball_classification_is_kept_with_the_unsupported_corner() {
        let run = cube_corner_with_a_face_without_surface(false);
        assert_noted_as_before(&run);
        assert_eq!(
            run.1.unsupported_corner_cause(),
            Some(&face_without_surface())
        );
    }

    #[test]
    fn a_failed_setback_classification_is_kept_with_the_unsupported_corner() {
        let run = cube_corner_with_a_face_without_surface(true);
        assert_noted_as_before(&run);
        assert_eq!(
            run.1.unsupported_corner_cause(),
            Some(&face_without_surface())
        );
    }

    /// Without the spoil the cube's corner is the Ball and the fillet builds: the spoil, not
    /// the case, is what fails the classifications above.
    /// #20216: a corner classification that fails with a cancellation, an unported call or a
    /// certificate out of its budget passes that error on, not an unsupported corner; any other
    /// failure (the face without a surface of #19803) is the unsupported corner keeping it. No
    /// model reaches the arms with the first kind today (no cancellation is polled under the
    /// classifications, and nothing under them makes an unported or not-certified error), so the
    /// errors are given to the arms' function as the classification would return them.
    #[test]
    fn a_classification_cancelled_or_unported_is_passed_on_not_an_unsupported_corner() {
        let mut k = Kernel::default();
        let body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let vertex = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .find(|v| crate::topology::vertex::point(&body, *v).unwrap() == Point3::ZERO)
            .unwrap();
        let not_certified = SolidError::blend(
            "blend::fillet_geom::tangent_end_rib",
            crate::error::blend::BlendFailure::NotCertified {
                halvings: 3,
                stations: 9,
            },
        );
        for given in [
            SolidError::cancelled("blend::blend_corner::ball"),
            SolidError::unported("evaluate_binormal", "unit"),
            not_certified,
        ] {
            match unclassified_corner::<FilletObject>(&body, vertex, given.clone()) {
                Err(e) => assert_eq!(e, given),
                Ok(made) => panic!("{given:?} became {made:?}"),
            }
        }
        match unclassified_corner::<FilletObject>(&body, vertex, face_without_surface()) {
            Ok(CornerCreation::Unsupported { location, cause }) => {
                assert_eq!(location, Some(Point3::ZERO));
                assert_eq!(cause, Some(face_without_surface()));
            }
            other => panic!("{other:?}"),
        }
    }

    /// Which of the three edges at a corner of [`box_in_torus`] are rounded: the box's upright
    /// edge `x|y` (x = y = 1) and the edges where the box's +x and +y faces meet the torus.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum TorusCornerEdge {
        XY,
        XTorus,
        YTorus,
    }

    /// What rounding some edges of a corner of [`box_in_torus`] gives.
    #[derive(Debug)]
    enum TorusCornerFillet {
        /// Built: whether the body passes the level-2 check.
        Built(bool),
        /// Refused as too large: its reason and the size it names.
        Refused(
            Option<crate::blend::fillet_executive::NoRoomReason>,
            Option<f64>,
        ),
        /// Failed otherwise.
        Failed(SolidError),
    }

    /// The unit box intersected with the torus about Z through (0, 0, 0.5), radii 1.0 and
    /// 0.6 (#20314): its corners where the +x and +y faces meet the torus are at
    /// (1, 1, 0.0659) and (1, 1, 0.934); the torus face ends on the box's bottom and top.
    fn box_in_torus(k: &mut Kernel) -> Brep {
        let bx =
            crate::primitive::api_primitives::create_box(k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let torus =
            crate::primitive::api_primitives::create_torus(k, Point3::new(0.0, 0.0, 0.5), 1.0, 0.6)
                .unwrap();
        crate::boolean::api_brep::boolean_intersection(k, bx, torus).unwrap()
    }

    /// The tolerances of the edges where the box's +x and +y faces meet the torus at the corner
    /// of [`box_in_torus`] nearest `near`: a refusal's fit margin is a thousand of the blended
    /// edge's tolerances (`FitMargin`).
    fn torus_corner_edge_tolerances(near: Point3) -> Vec<f64> {
        let mut k = Kernel::default();
        let body = box_in_torus(&mut k);
        let corner = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .min_by(|a, b| {
                let d = |v| (crate::topology::vertex::point(&body, v).unwrap() - near).length();
                d(*a).total_cmp(&d(*b))
            })
            .unwrap();
        let mut out = Vec::new();
        for e in crate::topology::brep::p1::edges(&body, None).unwrap() {
            let ends = crate::topology::edge::vertices(&body, e, None).unwrap();
            if !ends.contains(&Some(corner)) {
                continue;
            }
            let other = ends
                .iter()
                .flatten()
                .find(|v| **v != corner)
                .copied()
                .unwrap();
            let o = crate::topology::vertex::point(&body, other).unwrap();
            if (o.x - 1.0).abs() < 1e-9 && (o.y - 1.0).abs() < 1e-9 {
                continue; // the upright edge x|y
            }
            out.push(crate::topology::edge::tolerance(&body, e).unwrap());
        }
        out
    }

    /// Round `which` edges at the corner of [`box_in_torus`] nearest `near` by `radius`.
    fn round_torus_corner(
        near: Point3,
        which: &[TorusCornerEdge],
        radius: f64,
    ) -> TorusCornerFillet {
        let mut k = Kernel::default();
        let mut body = box_in_torus(&mut k);
        let corner = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .min_by(|a, b| {
                let d = |v| (crate::topology::vertex::point(&body, v).unwrap() - near).length();
                d(*a).total_cmp(&d(*b))
            })
            .unwrap();
        let at = crate::topology::vertex::point(&body, corner).unwrap();
        assert!((at - near).length() < 1e-3, "{at:?}");
        let mut edges = Vec::new();
        for e in crate::topology::brep::p1::edges(&body, None).unwrap() {
            let ends = crate::topology::edge::vertices(&body, e, None).unwrap();
            if !ends.contains(&Some(corner)) {
                continue;
            }
            let other = ends
                .iter()
                .flatten()
                .find(|v| **v != corner)
                .copied()
                .unwrap();
            let o = crate::topology::vertex::point(&body, other).unwrap();
            let kind = if (o.x - 1.0).abs() < 1e-9 && (o.y - 1.0).abs() < 1e-9 {
                TorusCornerEdge::XY
            } else if (o.x - 1.0).abs() < 1e-9 {
                TorusCornerEdge::XTorus
            } else {
                TorusCornerEdge::YTorus
            };
            if which.contains(&kind) {
                edges.push(e);
            }
        }
        assert_eq!(edges.len(), which.len(), "{which:?} at {at:?}");
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &edges, radius, 1, 1, 1.0)
            .unwrap();
        match session.do_fillet(&mut k) {
            Ok(()) => {
                drop(session);
                let check = crate::topology::brep::validation::check_brep(
                    &mut k,
                    &mut body,
                    crate::topology::brep::validation::CheckLevel::Level2,
                )
                .unwrap();
                TorusCornerFillet::Built(check.lines().is_empty())
            }
            Err(e) => match session.error_info().no_room_reason() {
                Some(reason) => {
                    TorusCornerFillet::Refused(Some(reason), session.fit_size().map(|f| f.size))
                }
                None => TorusCornerFillet::Failed(e),
            },
        }
    }

    /// #20314: two rounds whose rails leave the torus face across its rim (the box's bottom or
    /// top) meet at a corner of the box cut by a torus. From r* = 0.0958289 (closed form: the
    /// ball touching the +x and +y faces and the torus has its contact on the torus at the rim)
    /// both rails overflow; the overflow is not built where two overflowing rounds meet, so
    /// the blend is refused as leaving its face, naming r* less the fit margin. It failed in
    /// the rails' trim (a reversed interval) and at 0.0958 returned an invalid body. One
    /// overflowing round, alone or with the upright edge, still builds.
    #[test]
    fn two_overflowing_rounds_meeting_at_a_corner_are_refused_naming_where_the_corner_leaves_the_face(
    ) {
        use TorusCornerEdge::{XTorus, YTorus, XY};
        let r_star = 0.095_828_866_164_137_94;
        let low = Point3::new(1.0, 1.0, 0.0659);
        let high = Point3::new(1.0, 1.0, 0.934);
        let refused_or_built =
            |near: Point3, which: &[TorusCornerEdge], radius: f64| -> Option<f64> {
                match round_torus_corner(near, which, radius) {
                    TorusCornerFillet::Built(valid) => {
                        assert!(valid, "{which:?} at {near:?} r {radius}: built but invalid");
                        None
                    }
                    TorusCornerFillet::Refused(reason, fit) => {
                        assert_eq!(
                            reason,
                            Some(crate::blend::fillet_executive::NoRoomReason::RailLeavesFace),
                            "{which:?} at {near:?} r {radius}"
                        );
                        let fit = fit.unwrap_or_else(|| {
                            panic!("{which:?} at {near:?} r {radius}: refused naming no size")
                        });
                        // the bound is open: r* less the fit margin of the edge it is noted on,
                        // to the bisection's and the balls' solve accuracy (1e-6)
                        let margins = torus_corner_edge_tolerances(near);
                        assert!(
                            margins
                                .iter()
                                .any(|tol| (fit - (r_star - 1000.0 * tol)).abs() < 1e-6),
                            "{which:?} at {near:?} r {radius}: fit {fit}, r* {r_star}"
                        );
                        Some(fit)
                    }
                    TorusCornerFillet::Failed(e) => panic!("{which:?} at {near:?} r {radius}: {e}"),
                }
            };
        for near in [low, high] {
            // the x|torus + y|torus pair alone is another event: its rails are judged to fit
            // their faces (no overflow), and the corner where the two rounds meet leaves the
            // torus face; not this refusal's (#20359)
            let which = &[XY, XTorus, YTorus][..];
            if let Some(fit) = refused_or_built(near, which, 0.1) {
                assert!(
                    matches!(
                        round_torus_corner(near, which, fit),
                        TorusCornerFillet::Built(true)
                    ),
                    "{which:?} at {near:?} at its fit {fit}"
                );
            }
            refused_or_built(near, which, 0.0959);
            for radius in [0.09, 0.095] {
                assert!(
                    matches!(
                        round_torus_corner(near, &[XY, XTorus, YTorus], radius),
                        TorusCornerFillet::Built(true)
                    ),
                    "{near:?} r {radius}"
                );
            }
            refused_or_built(near, &[XY, XTorus, YTorus], 0.0958);
            for which in [&[XTorus][..], &[XTorus, XY][..]] {
                assert!(
                    matches!(
                        round_torus_corner(near, which, 0.1),
                        TorusCornerFillet::Built(true)
                    ),
                    "{which:?} at {near:?} r 0.1"
                );
            }
        }
    }

    /// #20359: the x|torus + y|torus pair alone at a corner of the box cut by a torus (the
    /// upright edge x|y left sharp). The rails are judged to fit their faces (their runs off
    /// the torus face lie past the edges' ends), so no overflow is chosen; but the corner where
    /// the two rounds meet, the ball touching the +x and +y faces and the torus, has its
    /// contact on the torus at z = 0.5 - d*0.6/(0.6 - r) (d = sqrt((0.6 - r)^2 - (rho - 1)^2),
    /// rho = sqrt(2)*(1 - r)), past the torus face's rim from r* = 0.0958289 up, while each
    /// round's End lies where its rail crosses that rim: at 0.1 the End (ball centre
    /// y = 0.90508) lies past the corner (y = 0.9), so the round has no length on the face. It
    /// failed in the rails' trim (a reversed interval); it is refused as leaving its face,
    /// naming r* less the fit margin (the size #20314's refusal names), and builds valid at
    /// that size and below.
    #[test]
    fn two_rounds_meeting_past_their_shared_face_s_rim_are_refused_naming_where_the_corner_leaves_it(
    ) {
        use TorusCornerEdge::{XTorus, YTorus};
        let r_star = 0.095_828_866_164_137_94;
        let which = &[XTorus, YTorus][..];
        for near in [Point3::new(1.0, 1.0, 0.0659), Point3::new(1.0, 1.0, 0.934)] {
            let margins = torus_corner_edge_tolerances(near);
            for radius in [0.1, 0.0959] {
                let TorusCornerFillet::Refused(reason, fit) =
                    round_torus_corner(near, which, radius)
                else {
                    panic!("{near:?} r {radius}: not refused");
                };
                assert_eq!(
                    reason,
                    Some(crate::blend::fillet_executive::NoRoomReason::RailLeavesFace),
                    "{near:?} r {radius}"
                );
                let fit = fit.unwrap_or_else(|| panic!("{near:?} r {radius}: no size named"));
                // open: r* less the fit margin (a thousand of the edge's tolerances), to the
                // bisection's and the balls' solve accuracy
                assert!(
                    margins
                        .iter()
                        .any(|tol| (fit - (r_star - 1000.0 * tol)).abs() < 1e-6),
                    "{near:?} r {radius}: fit {fit}, r* {r_star}"
                );
                assert!(
                    matches!(
                        round_torus_corner(near, which, fit),
                        TorusCornerFillet::Built(true)
                    ),
                    "{near:?} at its fit {fit}"
                );
            }
            for radius in [0.09, 0.095] {
                assert!(
                    matches!(
                        round_torus_corner(near, which, radius),
                        TorusCornerFillet::Built(true)
                    ),
                    "{near:?} r {radius}"
                );
            }
        }
    }

    #[test]
    fn the_unspoiled_cube_corner_builds() {
        let (result, error, _, _) = spoiled_cube_corner(|_, _| {});
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(error.unsupported_corner_cause(), None);
    }

    /// The pentagonal pyramid with three of its five apex edges rounded by 0.5:
    /// `do_fillet`'s result and the error info after it.
    fn pyramid_apex() -> (Result<()>, ErrorInfo<FilletObject>) {
        let mut k = Kernel::default();
        let mut body = pentagonal_pyramid(&mut k);
        let apex = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .find(|vertex| crate::topology::vertex::point(&body, *vertex).unwrap().z > 1.0)
            .unwrap();
        let side_edges = crate::topology::brep::p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|edge| {
                crate::topology::edge::vertices(&body, *edge, None)
                    .unwrap()
                    .contains(&Some(apex))
            })
            .collect::<Vec<_>>();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &side_edges[..3], 0.5, 1, 1, 1.0)
            .unwrap();
        let result = session.do_fillet(&mut k);
        (result, session.error_info().clone())
    }

    /// #19803: the failure a missing corner produces is the one `do_fillet`'s chain keeps a
    /// failed classification's error under (`finish::is_missing_corner`): the pyramid's apex,
    /// unsupported by its kind, gives it as the root of the later failure. Its corner made
    /// no classification, so nothing is kept under it and the chain is as before.
    #[test]
    fn the_missing_corner_is_the_root_a_classification_error_goes_under() {
        let (result, error) = pyramid_apex();
        let e = result.unwrap_err();
        assert!(finish::is_missing_corner(e.root_cause()), "{e:?}");
        assert_eq!(error.code, FilletErrorType::CornerUnsupported as i32);
        assert_eq!(error.unsupported_corner_cause(), None);
    }

    #[test]
    fn a_no_room_refusal_after_an_unsupported_corner_names_no_stale_site() {
        let mut k = Kernel::default();
        let mut body = pentagonal_pyramid(&mut k);
        let apex = crate::topology::brep::p1::vertices(&body, None)
            .unwrap()
            .into_iter()
            .find(|vertex| crate::topology::vertex::point(&body, *vertex).unwrap().z > 1.0)
            .unwrap();
        let side_edges = crate::topology::brep::p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|edge| {
                crate::topology::edge::vertices(&body, *edge, None)
                    .unwrap()
                    .iter()
                    .flatten()
                    .any(|vertex| *vertex == apex)
            })
            .collect::<Vec<_>>();
        let apex_point = crate::topology::vertex::point(&body, apex).unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &side_edges[..3], 0.5, 1, 1, 1.0)
            .unwrap();
        // step by step: the apex corner is noted unsupported, at the apex
        session.create_corners(&k, None).unwrap();
        let site = session.error_site();
        assert_eq!(
            (site.vertex.map(TargetVertex::id), site.at),
            (Some(apex), Some(apex_point))
        );
        // a later no-room refusal noted without a site does not name the apex
        assert!(session
            .executive
            .record_no_room(
                crate::blend::fillet_executive::NoRoomReason::RailLeavesFace,
                "no room"
            )
            .is_err());
        assert_eq!(session.error_info().code, FilletErrorType::NoRoom as i32);
        // (the record itself keeps the earlier fields, as upstream's overload does)
        assert_eq!(session.error_info().location, Some(apex_point));
        assert_eq!(session.error_site(), crate::error::Site::default());
        // a no-room refusal noted at a vertex names it again
        session.executive.error.note_vertex_error(
            Some(FilletObject::Topology(
                FilletBody::Target,
                EntityRef::Vertex(apex),
            )),
            Some(apex_point),
            FilStatus::Failure,
            FilletErrorType::NoRoom,
            Some("no room at the corner"),
        );
        let site = session.error_site();
        assert_eq!(
            (site.vertex.map(TargetVertex::id), site.at),
            (Some(apex), Some(apex_point))
        );
    }

    /// The band check's search for a point's foot on a band's run (#19243). Every way the
    /// foot on one edge can fail (a drop that fails, a drop that finds no point, an
    /// evaluation that fails), before, between or after edges whose feet are found, returns
    /// the failure for a sample on its face and drops a sample off it; no other edge's foot
    /// stands in for it. With every foot found, the nearest is kept and the sample is not
    /// classified.
    #[test]
    fn a_foot_that_cannot_be_found_on_the_run_is_not_replaced() {
        use crate::curve::curve::p6::DroppedPoint;
        use std::cell::Cell;
        /// How a test edge's foot comes out.
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Edge {
            /// Its foot is found, here.
            At(Point3),
            /// Its drop fails.
            DropFails,
            /// Its drop finds no point.
            NoPoint,
            /// Its drop finds a point whose evaluation fails.
            EvaluationFails,
        }
        fn failure() -> SolidError {
            SolidError::invalid_input("test", "injected failure")
        }
        let point = Point3::new(0.0, 0.0, 0.0);
        let near = Point3::new(1.0, 0.0, 0.0);
        let far = Point3::new(0.0, 5.0, 0.0);
        let classified = Cell::new(0);
        let search = |run: &[Edge], off_face: bool| {
            let foot = foot_on_run(
                point,
                run.iter().map(|&edge| Ok(edge)),
                |&edge, _| match edge {
                    Edge::DropFails => Err(failure()),
                    Edge::NoPoint => Ok(DroppedPoint::default()),
                    Edge::At(_) | Edge::EvaluationFails => Ok(DroppedPoint {
                        success: true,
                        parameter: 0.5,
                        distance: 0.0,
                    }),
                },
                |&edge, _| match edge {
                    Edge::At(q) => Ok(q),
                    _ => Err(failure()),
                },
                || {
                    classified.set(classified.get() + 1);
                    Ok(off_face)
                },
            );
            foot.map(|f| match f {
                FootOnRun::Found { edge, point, .. } => Some((edge, point)),
                FootOnRun::SampleOffFace => None,
            })
        };
        // every foot found: the nearest, and the sample is not classified
        let found = search(&[Edge::At(far), Edge::At(near)], false).unwrap();
        assert_eq!(found, Some((Edge::At(near), near)));
        assert_eq!(classified.get(), 0);
        // a run without edges is a defect, not a point
        assert_eq!(
            search(&[], false).unwrap_err().kind(),
            band_defect(RUN_EDGE_GATHERED).kind()
        );
        for failing in [Edge::DropFails, Edge::NoPoint, Edge::EvaluationFails] {
            for run in [
                vec![failing, Edge::At(far)],
                vec![Edge::At(far), failing, Edge::At(near)],
                vec![Edge::At(near), failing],
                vec![failing],
            ] {
                classified.set(0);
                let on_face = search(&run, false);
                let kind = if failing == Edge::NoPoint {
                    band_defect(RUN_EDGE_GATHERED).kind()
                } else {
                    failure().kind()
                };
                assert_eq!(
                    on_face.as_ref().map_err(SolidError::kind),
                    Err(kind),
                    "a sample on its face gets the failure"
                );
                assert_eq!(
                    search(&run, true).unwrap(),
                    None,
                    "a sample off its face is dropped"
                );
                assert_eq!(
                    classified.get(),
                    2,
                    "the sample is classified once per search"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
