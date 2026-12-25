
    use super::*;
    use crate::topology::Vertex;

    #[test]
    fn edges_both_made_and_deleted_leave_both_lists_in_order() {
        let e = EdgeId::from_index;
        let mut made = vec![e(7), e(3), e(9), e(3), e(1)];
        let mut deleted = vec![e(9), e(4), e(3), e(8), e(9)];
        drop_shared_edges(&mut made, &mut deleted);
        assert_eq!(made, vec![e(7), e(1)]);
        assert_eq!(deleted, vec![e(4), e(8)]);
        let (mut none, mut some) = (Vec::new(), vec![e(2), e(5)]);
        drop_shared_edges(&mut none, &mut some);
        assert!(none.is_empty());
        assert_eq!(some, vec![e(2), e(5)]);
    }

    #[test]
    fn a_failed_imprinted_squeeze_check_keeps_the_edge_and_a_cancel_stops() {
        assert!(!keep_edge_on_error(Err(SolidError::invalid_input(OP, "check"))).unwrap());
        assert!(!keep_edge_on_error(Err(SolidError::unported(OP, "check"))).unwrap());
        assert!(keep_edge_on_error(Ok(true)).unwrap());
        assert!(!keep_edge_on_error(Ok(false)).unwrap());
        let e = keep_edge_on_error(Err(SolidError::cancelled(OP))).unwrap_err();
        assert!(e.is_cancelled(), "{e:?}");
    }

    /// A closed 1 x 2 x 3 box (stitched, no lamina edges).
    fn status_box(k: &mut Kernel) -> Brep {
        crate::primitive::api_primitives::create_box(k, Point3::new(0.0, 0.0, 0.0), 1.0, 2.0, 3.0)
            .expect("box")
    }

    /// Two collinear straight wire edges meet at the origin while the shorter edge's far
    /// vertex sits at `(1, gap, 0)`, off the joined line's far end `(1, 0, 0)` by `gap`. The
    /// middle vertex allows the join; the surviving edge and far vertex have their own
    /// budgets, respectively the gap and twice the gap.
    #[test]
    fn a_targeted_line_join_keeps_the_existing_edge_and_vertex_tolerances() {
        use crate::curve::line::Line;
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::topology::api_files::write_brep_to_file;
        use crate::topology::brep_data_write::FromBrepEnv;
        use crate::topology::edge;
        use crate::topology::topology::NotifyRecords;

        let bytes = |k: &Kernel, b: &Brep| {
            let env = FromBrepEnv {
                attributes: &AttributeStore::default(),
                records: &NotifyRecords::new(),
                key_of: &crate::topology::loopuse::notify_ref,
                curve_key: &|_| ObjectKey(0),
                uv_curve_key: &|_| ObjectKey(0),
                surface_key: &|_| ObjectKey(0),
            };
            write_brep_to_file(k, Some(b), &env, false).unwrap()
        };
        let gap = 1e-4;
        for (targeted, edge_budget, vertex_budget, joins) in [
            (true, 0.5 * gap, 3.0 * gap, false),
            (true, 2.0 * gap, 1.5 * gap, false),
            (true, 2.0 * gap, 3.0 * gap, true),
            (false, 0.5 * gap, 1.5 * gap, true),
        ] {
            let mut k = Kernel::default();
            let mut b = Brep::new_with_infinite_region().unwrap();
            let line = |a, z| {
                let mut line = Line::from_points(a, z, 3);
                line.ensure_nurb(None).unwrap();
                Curve::from(line)
            };
            let long = line(Point3::new(-3.0, 0.0, 0.0), Point3::ZERO);
            let interval = long.natural_interval();
            let survivor = create_wire_edge_from_curve(&mut k, &mut b, long, interval).unwrap();
            let middle = edge::end_vertex(&b, survivor).unwrap().unwrap();
            let far = Point3::new(1.0, gap, 0.0);
            let short = line(Point3::ZERO, Point3::new(1.0, 0.0, 0.0));
            let short_interval = short.natural_interval();
            let region = b.infinite_region().unwrap();
            let (other, end) = plain_edit(&mut k, &mut b, |k, b, env| {
                make_wire_edge_vertex(
                    k,
                    b,
                    env,
                    region,
                    middle,
                    short,
                    short_interval,
                    OrientType::Same,
                    far,
                )
            })
            .unwrap();
            edge::set_tolerance(&mut b, survivor, edge_budget, false, true).unwrap();
            vertex::set_tolerance(&mut b, middle, 10.0 * gap, false, false).unwrap();
            vertex::set_tolerance(&mut b, end, vertex_budget, false, false).unwrap();
            let original = bytes(&k, &b);

            if targeted {
                remove_topological_joins(&mut k, &mut b, &[], &[middle]).unwrap();
            } else {
                remove_topological_edges_and_vertices(&mut k, &mut b, None, None).unwrap();
            }
            assert_eq!(b.vertex(middle).is_err(), joins);
            assert_eq!(b.edge(other).is_err(), joins);
            if targeted {
                assert_eq!(b.edge(survivor).unwrap().tolerance, edge_budget);
                assert_eq!(b.vertex(end).unwrap().tolerance, vertex_budget);
            } else {
                assert!(b.edge(survivor).unwrap().tolerance >= gap);
                assert!(b.vertex(end).unwrap().tolerance >= 2.0 * gap);
            }
            if !joins {
                assert_eq!(bytes(&k, &b), original);
            }
        }
    }

    /// #20373: an edge the join itself raised (`UpdateObjectTolerance`), with
    /// more edge uses than before the stitch, is one [`StitchRaises::joined`] gives, and
    /// [`keep_stitch_raises`] (which the stitch runs after its orientation) covers its UV
    /// trims and its vertices, though no face bound raised it. One of the box's line edges has a trim
    /// moved `1e-4` off it in UV and its tolerance raised from the box's to twice that (as a
    /// join raises it), below the moved trim's gap: the cover raises it over the gap. A
    /// filter keeping only the joined edges whose tolerance did not rise left it uncovered.
    #[test]
    fn an_edge_the_join_raised_covers_its_trims() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        let mut k = Kernel::default();
        let mut b = status_box(&mut k);
        let (e, x) = b
            .edge_list()
            .iter()
            .find_map(|&e| {
                let uses = &b.edge(e).unwrap().edgeuses;
                let trimmed: Vec<crate::topology::EdgeuseId> = uses
                    .iter()
                    .copied()
                    .filter(|&x| b.edgeuse(x).unwrap().uv_trim_curve.is_some())
                    .collect();
                (trimmed.len() >= 2).then(|| (e, trimmed[0]))
            })
            .expect("an edge trimmed on two faces");
        let (iv, was) = {
            let rec = b.edge(e).unwrap();
            (rec.interval, rec.tolerance)
        };
        let [a, z] = [iv.min(), iv.max()].map(|t| {
            b.edgeuse(x)
                .unwrap()
                .uv_trim_curve
                .as_ref()
                .unwrap()
                .evaluate_point(&k, t)
                .unwrap()
        });
        // Moved square to the trim, toward the middle of the plane's parameter box (a trim
        // off the box is not bounded, and is left as upstream leaves it).
        let f = crate::topology::edgeuse::p1::face(&b, x).unwrap().unwrap();
        let surface = b.face(f).unwrap().surface.clone().unwrap();
        let bx = surface.natural_uv_domain_if_built();
        let (mx, my) = (0.5 * (bx.min.x + bx.max.x), 0.5 * (bx.min.y + bx.max.y));
        let (nx, ny) = (a.y - z.y, z.x - a.x);
        let len = (nx * nx + ny * ny).sqrt();
        let toward = if (mx - a.x) * nx + (my - a.y) * ny >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let (dx, dy) = (toward * 1e-4 * nx / len, toward * 1e-4 * ny / len);
        let pw = vec![
            CPoint::new(a.x + dx, a.y + dy, NOZ, NOW),
            CPoint::new(z.x + dx, z.y + dy, NOZ, NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![iv.min(), iv.min(), iv.max(), iv.max()]).unwrap();
        let moved = Curve::from(BSplineCurve::from_nurb(nl, 2, false));
        // The moved trim's gap from the edge, sampled.
        let curve = b.edge(e).unwrap().curve.clone().unwrap();
        let gap = (0..=16)
            .map(|i| {
                let t = iv.evaluate(f64::from(i) / 16.0);
                let w = moved.evaluate_point(&k, t).unwrap();
                let on = surface
                    .evaluate_point(&k, crate::math::Point2::new(w.x, w.y))
                    .unwrap();
                curve.evaluate_point(&k, t).unwrap().distance(on)
            })
            .fold(0.0_f64, f64::max);
        b.edgeuse_mut(x).unwrap().uv_trim_curve = Some(moved);
        // The stitch's record: every other edge as it is, this one at the tolerance before
        // and with one use fewer; then the join's raise.
        let uses = b.edge(e).unwrap().edgeuses.len();
        let mut raises = StitchRaises::before(&b);
        raises.0.insert(e, (was.to_bits(), uses - 1));
        let raised = 2.0 * was;
        assert!(
            raised < gap,
            "the join's raise {raised:e} under the gap {gap:e}"
        );
        b.edge_mut(e).unwrap().tolerance = raised;
        let joined = raises.joined(&b);
        assert_eq!(joined, vec![e]);
        keep_stitch_raises(&k, &mut b, &[], &joined).unwrap();
        let tol = b.edge(e).unwrap().tolerance;
        assert!(tol >= gap, "{tol:e} covers the trim's gap {gap:e}");
        assert!(tol <= 2.0 * gap, "{tol:e} near the gap {gap:e}");
        // (`cover_vertex_ends`: a vertex is kept at least its edges' tolerance)
        for v in [
            crate::topology::edge::start_vertex(&b, e).unwrap().unwrap(),
            crate::topology::edge::end_vertex(&b, e).unwrap().unwrap(),
        ] {
            let vt = b.vertex(v).unwrap().tolerance;
            assert!(vt >= tol, "vertex {} at {vt:e} under {tol:e}", v.index());
        }
    }

    /// #15718: when both ends of a joined line edge grow, each is judged against the
    /// other's grown tolerance. The box's 3-long edge on x = y = 0 has both vertices moved
    /// 0.8 off it, away from the box: each needs a tolerance of 1.6 to cover its gap, which
    /// fits beside the other's old tolerance (1.6 < 3) and beside its other neighbours
    /// (1.66 and 2.63 away), but the two grown balls overlap (1.6 + 1.6 > 3). The cover is
    /// refused at the first end and grows nothing.
    #[test]
    fn a_joined_edge_whose_two_grown_ends_overlap_is_refused() {
        let mut k = Kernel::default();
        let mut b = status_box(&mut k);
        let mut found = None;
        for &e in b.edge_list() {
            let ed = b.edge(e).expect("edge");
            let c = ed.curve.as_ref().expect("curve");
            let p = c.evaluate_point(&k, ed.interval.min()).expect("start");
            let q = c.evaluate_point(&k, ed.interval.max()).expect("end");
            if p.x == 0.0 && p.y == 0.0 && q.x == 0.0 && q.y == 0.0 {
                found = Some(e);
            }
        }
        let e = found.expect("the edge on x = y = 0");
        let ends = [
            crate::topology::edge::start_vertex(&b, e).unwrap().unwrap(),
            crate::topology::edge::end_vertex(&b, e).unwrap().unwrap(),
        ];
        let off = 0.8 / std::f64::consts::SQRT_2;
        let before: Vec<f64> = ends
            .iter()
            .map(|&v| {
                let vx = b.vertex_mut(v).unwrap();
                vx.point = Point3::new(-off, -off, vx.point.z);
                vx.tolerance
            })
            .collect();
        let r = cover_joined_line_gaps(&k, &mut b, e);
        let Err(SolidError::Failed(f)) = &r else {
            panic!("a refusal, got {r:?}");
        };
        let crate::error::Reason::Topology(TopologyFailure::JoinedVertexReaches {
            needed,
            fits_below,
        }) = f.reason
        else {
            panic!("a joined vertex that reaches, got {r:?}");
        };
        assert!((needed - 1.6).abs() < 1e-9, "needed {needed}");
        let fits = fits_below.expect("a tolerance fits");
        assert!(fits > 1.3 && fits < 1.5, "fits below {fits}");
        for (&v, t) in ends.iter().zip(before) {
            assert_eq!(b.vertex(v).unwrap().tolerance, t, "nothing grown");
        }
    }

    /// fork 60a8a51 (`SmBrep::StitchAndOrient`, `SER(this->StitchFaces(..))`): an edge
    /// without curve fails the first stitch pass, and the stitch's error reaches the
    /// caller (upstream drops it and reports success).
    #[test]
    fn stitch_and_orient_passes_on_a_failed_stitch() {
        let mut k = Kernel::default();
        let mut b = status_box(&mut k);
        let e = *b.edge_list().first().expect("edge");
        b.edge_mut(e).expect("edge").curve = None;
        let r = stitch_and_orient(&mut k, &mut b, &StitchAndOrientOptions::default());
        assert!(
            matches!(
                r,
                Err(SolidError::InvalidInput {
                    operation: "heal::stitch::p2",
                    ..
                })
            ),
            "{r:?}"
        );
    }

    /// fork 60a8a51 (`SmBrep::FindInfiniteRegion`, `SER(CalculateBoundingBox(sBBox))`,
    /// reached from the stitch pass of `SmBrep::StitchAndOrient`): a face without
    /// surface fails the B-rep's box, and the box's error reaches the caller (upstream's
    /// region search goes on with an empty box, its ray finds nothing (`SM_ERR`) and
    /// `StitchAndOrient` drops that).
    #[test]
    fn stitch_and_orient_passes_on_a_failed_region_box() {
        let mut k = Kernel::default();
        let mut b = status_box(&mut k);
        let f = *b.face_list().first().expect("face");
        b.face_mut(f).expect("face").surface = None;
        let mut lamina = 0;
        let tolerance = initial_stitch_tolerance(b.tolerance(), 0.0);
        let stitched = stitch_faces(
            &mut k,
            &mut b.clone_standing_for_self().unwrap(),
            tolerance,
            false,
            &mut lamina,
            None,
            None,
        );
        let r = stitch_and_orient(&mut k, &mut b, &StitchAndOrientOptions::default());
        let box_error = |r: &Result<()>| {
            matches!(
                r,
                Err(SolidError::InvalidInput {
                    operation: "query::face::p1::calculate_bounding_box",
                    ..
                })
            )
        };
        assert!(box_error(&stitched), "{stitched:?}");
        assert!(box_error(&r), "{r:?}");
    }

    /// `MakeEdgeInFace` names the end whose vertex sector it did not find, and a missing
    /// face, keeping the null-pointer status and the no-sector operation.
    #[test]
    fn a_missing_sector_names_its_end() {
        use crate::error::SM_ERR_NULL_POINTER;
        struct Backend {
            calls: usize,
            miss: usize,
        }
        impl FaceEdgeBackend for Backend {
            type Face = ();
            type Vertex = ();
            type Curve = ();
            type UvCurve = ();
            type Vertexuse = ();
            type Output = ();
            fn validate_face(&self, (): ()) -> Result<()> {
                Ok(())
            }
            fn tolerance(&self) -> Result<f64> {
                Ok(1e-6)
            }
            fn sector(
                &mut self,
                (): (),
                _vertex: Option<()>,
                (): &(),
                _uv: Option<&()>,
                _start: f64,
                _end: f64,
                _orientation: OrientType,
                _tolerance: f64,
                _all: bool,
            ) -> Result<Option<()>> {
                self.calls += 1;
                Ok((self.calls != self.miss).then_some(()))
            }
            fn insert(
                &mut self,
                (): (),
                (): (),
                (): (),
                (): (),
                _uv: Option<()>,
                _interval: Extent1d,
                _orientation: OrientType,
                _max_gap: f64,
                (): &mut (),
            ) -> Result<()> {
                Ok(())
            }
        }
        let run = |face: Option<()>, miss: usize| {
            let mut backend = Backend { calls: 0, miss };
            make_edge_with_backend(
                &mut backend,
                true,
                face,
                Some(()),
                Some(()),
                (),
                None,
                Extent1d::from_min_max(0.0, 1.0),
                OrientType::Same,
                1e-7,
                &mut (),
            )
        };
        for (miss, at_end) in [(1, false), (2, true)] {
            let e = run(Some(()), miss).unwrap_err();
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::NoVertexSector { at_end })
            );
            assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
            assert!(is_no_vertex_sector(&e), "{e}");
        }
        run(Some(()), 0).unwrap();
        let e = run(None, 0).unwrap_err();
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoFaceGiven));
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert!(!is_no_vertex_sector(&e));
    }

    #[test]
    fn supplied_uv_reaches_both_sectors_and_insertion() {
        struct Backend {
            sectors: std::cell::RefCell<Vec<(f64, f64, OrientType)>>,
        }
        impl FaceEdgeBackend for Backend {
            type Face = ();
            type Vertex = ();
            type Curve = ();
            type UvCurve = String;
            type Vertexuse = ();
            type Output = Option<String>;
            fn validate_face(&self, (): ()) -> Result<()> {
                Ok(())
            }
            fn tolerance(&self) -> Result<f64> {
                Ok(1e-6)
            }
            fn sector(
                &mut self,
                (): (),
                _vertex: Option<()>,
                (): &(),
                uv: Option<&String>,
                start: f64,
                end: f64,
                orientation: OrientType,
                tolerance: f64,
                all: bool,
            ) -> Result<Option<()>> {
                assert_eq!(uv.map(String::as_str), Some("trace-489"));
                assert_eq!(tolerance, 1e-6);
                assert!(!all);
                self.sectors.borrow_mut().push((start, end, orientation));
                Ok(Some(()))
            }
            fn insert(
                &mut self,
                (): (),
                (): (),
                (): (),
                (): (),
                uv: Option<String>,
                interval: Extent1d,
                _orientation: OrientType,
                max_gap: f64,
                output: &mut Self::Output,
            ) -> Result<()> {
                assert_eq!(interval, Extent1d::from_min_max(-3.0, 7.0));
                assert_eq!(max_gap, 2e-7);
                *output = uv;
                Ok(())
            }
        }
        for orientation in [OrientType::Same, OrientType::Opposite] {
            let mut backend = Backend {
                sectors: std::cell::RefCell::new(Vec::new()),
            };
            let mut output = None;
            make_edge_with_backend(
                &mut backend,
                true,
                Some(()),
                Some(()),
                Some(()),
                (),
                Some(String::from("trace-489")),
                Extent1d::from_min_max(-3.0, 7.0),
                orientation,
                2e-7,
                &mut output,
            )
            .unwrap();
            assert_eq!(output.as_deref(), Some("trace-489"));
            let expected = if orientation == OrientType::Same {
                vec![
                    (-3.0, 7.0, OrientType::Same),
                    (7.0, -3.0, OrientType::Opposite),
                ]
            } else {
                vec![
                    (7.0, -3.0, OrientType::Opposite),
                    (-3.0, 7.0, OrientType::Same),
                ]
            };
            assert_eq!(*backend.sectors.borrow(), expected);
        }
    }

    /// The caller's argument and body causes, reached through the public entry points,
    /// keep upstream's statuses.
    #[test]
    fn the_callers_input_is_refused_by_cause_with_upstreams_status() {
        use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
        let status = |e: &SolidError| (e.topology_failure().copied(), e.upstream_status());
        let mut k = Kernel::default();

        // no regions to keep given, and a B-rep with no finite region
        let mut b = Brep::new();
        let e = make_manifold(&mut k, &mut b, Some(&[]), false).unwrap_err();
        assert_eq!(
            status(&e),
            (Some(TopologyFailure::NoRegionsToKeepGiven), Some(SM_ERR))
        );
        let e = make_manifold(&mut k, &mut b, None, false).unwrap_err();
        assert_eq!(
            status(&e),
            (Some(TopologyFailure::NoFiniteRegion), Some(SM_ERR))
        );

        // a B-rep without an infinite region: the null-pointer status
        let mut b = Brep::new();
        assert!(b.infinite_region().is_none());
        let line = Curve::from(
            BSplineCurve::create_line_segment(3, Point3::ZERO, Point3::new(1.0, 0.0, 0.0)).unwrap(),
        );
        let interval = line.natural_interval();
        let e = create_wire_edge_from_curve(&mut k, &mut b, line, interval).unwrap_err();
        assert_eq!(
            status(&e),
            (
                Some(TopologyFailure::NoInfiniteRegion),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);

        // no vertex given, and a vertex on no edge
        let mut b = Brep::new();
        let v = b.add_vertex_record(Vertex::default()).unwrap();
        let e = glue_vertices(&mut k, &mut b, Some(v), None, None).unwrap_err();
        assert_eq!(
            status(&e),
            (
                Some(TopologyFailure::NoVertexGiven),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        let e = delete_topological_vertex(&mut k, &mut b, true, None, None).unwrap_err();
        assert_eq!(
            status(&e),
            (
                Some(TopologyFailure::NoVertexGiven),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        let e = delete_topological_vertex(&mut k, &mut b, true, Some(v), None).unwrap_err();
        assert_eq!(
            status(&e),
            (
                Some(TopologyFailure::VertexNotOnTwoEdges { edges: 0 }),
                Some(SM_ERR)
            )
        );
        let e = delete_topological_vertex(&mut k, &mut b, false, Some(v), None).unwrap_err();
        assert_eq!(
            status(&e),
            (Some(TopologyFailure::EditingDisabled), Some(SM_ERR))
        );
    }

    #[test]
    fn squeeze_cleanup_continues_after_typed_native_failures() {
        let errors = [
            SolidError::sm_err("SmStitch::StitchVertexPairs"),
            SolidError::NotFound {
                operation: "SmStitch::SplitEdgesWithVertices",
                entity: crate::error::EntityRef::Edge(EdgeId::from_index(2)),
            },
            SolidError::Degenerate {
                operation: "SmStitch::StitchEdgesOfVertices",
                entity: None,
            },
        ];
        // every native stitch failure is kept, the first one as the cause, and the
        // cleanup goes on; an unported callee still propagates
        let first = errors[0].clone();
        let mut failed = None;
        for error in errors {
            assert_eq!(ignored_keeping(Err::<(), _>(error), &mut failed), Ok(None));
            assert_eq!(failed.as_ref(), Some(&first));
        }
        assert_eq!(ignored_keeping(Ok(()), &mut failed), Ok(Some(())));
        assert_eq!(failed.as_ref(), Some(&first));
        let e = caused(TopologyFailure::FaceStitchFailed, failed);
        assert_eq!(e.cause(), Some(&first));
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::FaceStitchFailed)
        );

        let mut failed = None;
        let missing = SolidError::unported("SmStitch::StitchVertexPairs", "heal.stitch_p2");
        assert_eq!(
            ignored_keeping(Err::<(), _>(missing.clone()), &mut failed),
            Err(missing)
        );
        assert!(failed.is_none());
        // with nothing kept, the failure has no cause
        assert_eq!(caused(TopologyFailure::CurvesNotJoined, None).cause(), None);
    }

    #[test]
    fn failure_outputs_follow_native_lifecycle() {
        let mut b = Brep::new();
        let v = b.add_vertex_record(Vertex::default()).unwrap();
        let mut edge = Some(EdgeId::from_index(3));
        // With `SmBrep::DeleteVertex` (topology.brep_p4) and `Notify` ported, the
        // isolated-vertex branch runs; upstream ignores DeleteVertex's status and the
        // fork passes it on (WR-658, tangency-labs/smlib 60a8a51), here its refusal on a
        // B-rep whose editing is disabled. The deleted-edge output is still reset first.
        let r = combine_coincident_vertices(&mut Kernel::default(), &mut b, v, v, &mut edge);
        assert!(
            matches!(&r, Err(e) if e.sm_status() == Some(1001)
                && e.to_string().contains("editing is not enabled")),
            "{r:?}"
        );
        assert!(edge.is_none());
        let mut out = SqueezedFace {
            deleted_vertices: vec![v],
            new_edges: vec![EdgeId::from_index(1)],
            deleted_edges: vec![EdgeId::from_index(2)],
        };
        assert!(squeeze_face(
            &mut Kernel::default(),
            &mut b,
            false,
            FaceId::from_index(0),
            None,
            &mut out
        )
        .is_err());
        assert_eq!(out, SqueezedFace::default());
    }

    #[test]
    fn identity_precedes_tolerance_update_and_notifications() {
        let mut b = Brep::new();
        let mut k = Kernel::default();
        let v = b
            .add_vertex_record(Vertex {
                point: Vec3::new(1., 2., 3.),
                tolerance: 42.,
                ..Vertex::default()
            })
            .unwrap();
        let original = b.vertex(v).unwrap().clone();
        transform(&mut k, &mut b, &Axis2Placement::IDENTITY, None, true).unwrap();
        assert_eq!(b.vertex(v).unwrap(), &original);
        assert_eq!(b.vertices().len(), 1);
        assert!(remove_faces(&mut k, &mut b, true, &[]).is_ok());
        assert!(remove_faces(&mut k, &mut b, false, &[]).is_err());
    }

    /// A 10 x 20 x 30 box with the first vertex, the first face and the first edge at
    /// `1e-3`, and the second edge at `1e-7` (WR-507, #1520).
    fn box_with_tolerances(k: &mut Kernel) -> (Brep, [EdgeId; 2], VertexId, FaceId) {
        let mut b = crate::primitive::api_primitives::create_box(k, Point3::ZERO, 10.0, 20.0, 30.0)
            .unwrap();
        let edges = brep_edges(&b).unwrap();
        let (wide, narrow) = (edges[0], edges[1]);
        let v = brep_vertices(&b).unwrap()[0];
        let f = brep_faces(&b).unwrap()[0];
        crate::topology::edge::set_tolerance(&mut b, wide, 1e-3, false, false).unwrap();
        crate::topology::edge::set_tolerance(&mut b, narrow, 1e-7, false, false).unwrap();
        vertex::set_tolerance(&mut b, v, 1e-3, false, false).unwrap();
        set_face_tolerance(&mut b, f, 1e-3, false, false).unwrap();
        (b, [wide, narrow], v, f)
    }

    /// Relative comparison: `got` must equal `want` to 1e-12 of `want`.
    fn assert_tol(what: &str, got: f64, want: f64) {
        assert!(
            (got - want).abs() <= 1e-12 * want,
            "{what}: tolerance {got:e}, want {want:e}"
        );
    }

    /// WR-507 (#1520): the 4x4 overload of `SmBrep::Transform` passes a unit scale, so a
    /// mirror (scale `(-1, 1, 1)`) or a rotation (unit scale) must keep a wider edge
    /// tolerance and a scale of 2 must double it. Upstream resets it to the body's.
    #[test]
    fn transform_scales_each_tolerance_wr507() {
        let (s, c) = (0.5_f64.sqrt(), 0.5_f64.sqrt());
        let rotate = Axis2Placement::new(Point3::ZERO, Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0));
        // (name, placement, scale, wide tolerance, narrow tolerance; `None` = body)
        let cases: [(&str, Axis2Placement, Vec3, f64, Option<f64>); 3] = [
            (
                "mirror",
                Axis2Placement::IDENTITY,
                Vec3::new(-1.0, 1.0, 1.0),
                1e-3,
                Some(1e-7),
            ),
            ("rotate", rotate, Vec3::new(1.0, 1.0, 1.0), 1e-3, Some(1e-7)),
            (
                "scale 2",
                Axis2Placement::IDENTITY,
                Vec3::new(2.0, 2.0, 2.0),
                2e-3,
                None,
            ),
        ];
        for (name, placement, scale, wide, narrow) in cases {
            let mut k = Kernel::default();
            let (mut b, [wide_edge, narrow_edge], v, f) = box_with_tolerances(&mut k);
            transform(&mut k, &mut b, &placement, Some(scale), true).unwrap();
            let body = b.tolerance();
            assert_tol(
                &format!("{name}: wide edge"),
                crate::topology::edge::tolerance(&b, wide_edge).unwrap(),
                wide,
            );
            assert_tol(
                &format!("{name}: vertex"),
                vertex::tolerance(&b, v).unwrap(),
                wide,
            );
            assert_tol(
                &format!("{name}: face"),
                crate::topology::face::p2::tolerance(&b, f).unwrap(),
                wide,
            );
            assert_tol(
                &format!("{name}: narrow edge"),
                crate::topology::edge::tolerance(&b, narrow_edge).unwrap(),
                narrow.unwrap_or(body),
            );
        }
    }

    /// WR-508 (#1521): a lone torus, which this port's `create_torus` gives a single vertex,
    /// so no vertex spans a size: upstream sizes the scaled body from that one-point vertex
    /// box (size zero), and the model size and body tolerance come out zero. The port
    /// sizes it from its bounding box, as a torus made at the scaled size is.
    #[test]
    fn transform_sizes_a_body_without_vertices_wr508() {
        for scale in [2.0, 0.5] {
            let mut k = Kernel::default();
            let mut torus =
                crate::primitive::api_primitives::create_torus(&mut k, Point3::ZERO, 6.0, 2.0)
                    .unwrap();
            assert_eq!(torus.vertices().len(), 1);
            let s = Vec3::new(scale, scale, scale);
            transform(&mut k, &mut torus, &Axis2Placement::IDENTITY, Some(s), true).unwrap();
            let mut direct_k = Kernel::default();
            let direct = crate::primitive::api_primitives::create_torus(
                &mut direct_k,
                Point3::ZERO,
                6.0 * scale,
                2.0 * scale,
            )
            .unwrap();
            let got = torus.tolerance();
            assert!(
                got > 0.0 && got >= direct.tolerance() * (1.0 - 1e-12),
                "scale {scale}: body tolerance {got:e}, direct {:e}",
                direct.tolerance()
            );
        }
    }

    #[test]
    fn empty_face_removal_preserves_an_existing_mark_lock() {
        use crate::geom::context::MarkType;
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let mut outer = MarkLock::new(core::slice::from_mut(&mut k.context), 0, ALL_MARKS).unwrap();
        let held = outer.mark_type();
        let marks = [
            MarkType::Mark,
            MarkType::Mark2,
            MarkType::Mark3,
            MarkType::MarkIo,
            MarkType::MarkAssert,
        ];
        let before = marks.map(|m| k.context.current_mark(m));
        remove_faces(&mut k, &mut b, true, &[]).unwrap();
        assert!(k.context.is_mark_locked(held));
        let advanced: Vec<_> = marks
            .into_iter()
            .zip(before)
            .filter(|(m, n)| k.context.current_mark(*m) != *n)
            .collect();
        assert_eq!(advanced.len(), 1);
        assert_ne!(advanced[0].0, held);
        assert_eq!(k.context.current_mark(advanced[0].0), advanced[0].1 + 2);
        assert!(!k.context.is_mark_locked(advanced[0].0));
        let before_refusal = marks.map(|m| k.context.current_mark(m));
        assert!(remove_faces(&mut k, &mut b, false, &[]).is_err());
        assert_eq!(marks.map(|m| k.context.current_mark(m)), before_refusal);
        outer
            .release(core::slice::from_mut(&mut k.context))
            .unwrap();
        assert!(!k.context.is_mark_locked(held));
    }
    #[test]
    fn pending_failure_detaches_borrowed_dependent_attributes() {
        use crate::geom::attribute::{Attribute, AttributeStore, Behavior, ObjectKey};
        let mut store = AttributeStore::new();
        let key = ObjectKey(91);
        let attribute = store
            .insert(Attribute::long(10000, 12, Behavior::Copy))
            .unwrap();
        store.add_attribute(key, attribute).unwrap();
        {
            let _pending = PendingTopology::new(Some((key, 7_u32)), &mut store);
        }
        assert!(store.attributes(key).is_empty());
        // A normal clear would delete this dependent attribute; pending cleanup
        // must retain the caller's allocation so a reader can retry it elsewhere.
        assert!(store.get(attribute).is_some());
        store.add_attribute(ObjectKey(92), attribute).unwrap();
    }

    #[test]
    fn pending_release_preserves_attributes_and_transfers_object() {
        use crate::geom::attribute::{Attribute, AttributeStore, Behavior, ObjectKey};
        let mut store = AttributeStore::new();
        let key = ObjectKey(91);
        let attribute = store
            .insert(Attribute::long(10000, 12, Behavior::Copy))
            .unwrap();
        store.add_attribute(key, attribute).unwrap();
        let mut pending = PendingTopology::new(Some((key, 7_u32)), &mut store);
        *pending.object_mut().unwrap() = 8;
        assert_eq!(pending.release(), Some((key, 8)));
        assert_eq!(store.attributes(key), vec![attribute]);
    }

    #[test]
    fn issued_body_glue_notifies_real_caller_and_keeps_failure_prefix() {
        use crate::geom::attribute::{ids, Attribute, AttributeStore, Behavior};
        use crate::topology::edge::notification_test_support as callbacks;

        for separate_region in [false, true] {
            let mut k = Kernel::default();
            let mut b = crate::primitive::api_primitives::create_box(
                &mut k,
                Point3::ZERO,
                10.0,
                20.0,
                30.0,
            )
            .unwrap();
            let original_key = b.key();
            let serial = b.notify_serial().unwrap();
            let key_of = |entity| crate::topology::brep::p3::topology_ref(serial, entity);
            let body = key_of(crate::EntityRef::Brep(crate::topology::BrepId::from_index(
                0,
            )));
            assert_ne!(body.key, original_key);
            let survivor = b.vertex_list()[0];
            let deleted = if separate_region {
                let region = b
                    .add_region_record(crate::topology::Region::default())
                    .unwrap();
                let mut setup_records = crate::topology::topology::NotifyRecords::new();
                crate::topology::brep::p3::seed_records(&mut setup_records, &b, &key_of);
                let mut setup_attributes = AttributeStore::default();
                crate::topology::brep::p9::make_shell_vertex_with_kernel_context(
                    &mut k,
                    &mut b,
                    Some(region),
                    Point3::new(40.0, 0.0, 0.0),
                    &mut crate::topology::edge::NotificationStores {
                        records: &mut setup_records,
                        attributes: &mut setup_attributes,
                        key_of: &key_of,
                    },
                )
                .unwrap()
                .1
            } else {
                b.vertex_list()[1]
            };
            let survivor_ref = key_of(crate::EntityRef::Vertex(survivor));
            let deleted_ref = key_of(crate::EntityRef::Vertex(deleted));
            let mut records = crate::topology::topology::NotifyRecords::new();
            crate::topology::brep::p3::seed_records(&mut records, &b, &key_of);
            let mut attributes = AttributeStore::default();
            let marker = attributes
                .insert(Attribute::long(ids::USER_1, 917, Behavior::Reference))
                .unwrap();
            attributes.add_attribute(body.key, marker).unwrap();
            let events = callbacks::install(&mut k.context);
            let result =
                crate::geom::context::Context::with_notification_context(&mut k, |k, context| {
                    let mut env = EditNotifyEnv {
                        records: &mut records,
                        attributes: &mut attributes,
                        context: Some(context),
                        key_of: &key_of,
                    };
                    glue_with_body_identity(
                        k,
                        &mut b,
                        Some(survivor),
                        Some(deleted),
                        None,
                        &mut env,
                        body,
                    )
                })
                .unwrap();
            callbacks::assert_installed(&k.context, &events);
            assert_eq!(b.key(), original_key);
            assert_eq!(attributes.users(marker).unwrap(), &[body.key]);
            assert_eq!(attributes.get(marker).unwrap().long_value(), Some(917));
            let events = events.lock().unwrap();
            assert_eq!(events[0].caller, body);
            assert_eq!(events[0].operation, NotifyOperation::PreEdit);
            assert_eq!(events[0].data, [Some(body), None, None]);
            assert_eq!((events[0].callback, events[1].callback), ("user", "system"));
            if separate_region {
                assert!(result.is_err());
                assert_eq!(events.len(), 6);
                assert!(b.vertex_list().contains(&deleted));
            } else {
                result.unwrap();
                assert!(!b.vertex_list().contains(&deleted));
                assert!(events.iter().any(|event| event.caller == survivor_ref
                    && event.operation == NotifyOperation::PreEdit
                    && event.data == [Some(survivor_ref), Some(body), None]));
                assert!(events.iter().any(|event| event.caller == body
                    && event.operation == NotifyOperation::MergeInBrep
                    && event.data == [Some(survivor_ref), Some(deleted_ref), Some(body)]));
            }
            assert!(!events.iter().any(|event| event.caller.key == original_key));
        }
    }

    #[test]
    fn glue_alias_precedes_arena_access_and_notifications() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        // Even a stale equal handle is only compared, never dereferenced natively.
        let stale = Some(VertexId::from_index(999));
        glue_vertices(&mut k, &mut b, stale, stale, None).unwrap();
        glue_vertices(&mut k, &mut b, None, None, None).unwrap();
        assert!(b.vertices().is_empty());
    }

    /// #25048: the no-sector failure is told by its cause, at either end; a failure of
    /// another cause is not one, even at `MakeEdgeInFace`'s operation with the same status.
    #[test]
    fn no_vertex_sector_is_the_missing_sector_cause() {
        use crate::error::replaced_upstream_samples::{native_failures, replaced_upstream};
        for at_end in [false, true] {
            let e = SolidError::topology(
                NO_VERTEX_SECTOR_OP,
                TopologyFailure::NoVertexSector { at_end },
            );
            assert!(is_no_vertex_sector(&e), "{e:?}");
        }
        for other in replaced_upstream(NO_VERTEX_SECTOR_OP, SM_ERR_NULL_POINTER, None)
            .into_iter()
            .chain(native_failures(NO_VERTEX_SECTOR_OP, SM_ERR_NULL_POINTER))
        {
            assert!(!is_no_vertex_sector(&other), "{other:?}");
        }
        assert!(!is_no_vertex_sector(&SolidError::topology(
            NO_VERTEX_SECTOR_OP,
            TopologyFailure::NoFaceGiven
        )));
    }

    /// A wire edge whose curve is the UV line from `uv0` to `uv1` on `surface`, and the
    /// edge's interval.
    fn curve_on_surface_edge(
        k: &mut Kernel,
        b: &mut Brep,
        surface: crate::surface::surface::Surface,
        uv0: Point3,
        uv1: Point3,
    ) -> (EdgeId, Extent1d) {
        use crate::curve::crv_on_surf::CrvOnSurf;
        use crate::curve::line::Line;
        let uv = Curve::from(Line::from_points(uv0, uv1, 2));
        let cos = Curve::from(CrvOnSurf::new(k, uv, surface, None, 2).expect("curve on surface"));
        let ivl = cos.natural_interval();
        let e = create_wire_edge_from_curve(k, b, cos, ivl).expect("wire edge");
        (e, ivl)
    }

    /// WR-598 takes an iso curve only for an exactly constant UV coordinate, u or v. On
    /// `S(u, v) = (u / EFF_ZERO, v, u v / EFF_ZERO)` over `[0, 1]^2` the UV line from
    /// `(0, 0)` to `(EFF_ZERO / 2, 1)` drifts in u by less than `EFF_ZERO` times the domain
    /// (the fork's test), yet its far end is `(0.5, 1, 0.5)` and the `u = 0` iso curve's
    /// `(0, 1, 0)`: it is not converted. The exactly constant `u = 0.5` line is. The same
    /// with u and v swapped, for the constant-v branch.
    #[test]
    fn wr598_only_an_exactly_constant_uv_line_is_an_iso_curve() {
        use crate::math::EFF_ZERO;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let big = 1.0 / EFF_ZERO;
        // (the varying-u surface, then its swap: S(u, v) = (u, v / EFF_ZERO, u v / EFF_ZERO))
        for swap in [false, true] {
            let at = |u: f64, v: f64| {
                if swap {
                    Point3::new(v, u, 0.0)
                } else {
                    Point3::new(u, v, 0.0)
                }
            };
            let space = |x: f64, y: f64, z: f64| {
                if swap {
                    Point3::new(y, x, z)
                } else {
                    Point3::new(x, y, z)
                }
            };
            let mut k = Kernel::default();
            let mut b = Brep::new_with_infinite_region().expect("brep");
            let patch = BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                if swap {
                    Point3::new(1.0, 0.0, 0.0)
                } else {
                    Point3::new(big, 0.0, 0.0)
                },
                if swap {
                    Point3::new(0.0, big, 0.0)
                } else {
                    Point3::new(0.0, 1.0, 0.0)
                },
                if swap {
                    Point3::new(1.0, big, big)
                } else {
                    Point3::new(big, 1.0, big)
                },
            )
            .expect("patch");
            let surface = crate::surface::surface::Surface::from(patch);
            let (drift, drift_ivl) = curve_on_surface_edge(
                &mut k,
                &mut b,
                surface.clone(),
                at(0.0, 0.0),
                at(EFF_ZERO / 2.0, 1.0),
            );
            let end = edge_curve(&b, drift)
                .expect("curve")
                .evaluate_point(&k, drift_ivl.max())
                .expect("end");
            assert!(
                end.closer_than(1e-9, space(0.5, 1.0, 0.5)),
                "swap {swap}: {end:?}"
            );
            let tol = b.edge(drift).expect("edge").tolerance;
            let converted = exact_bspline_of_edge(&k, &b, drift, drift_ivl, tol).expect("answers");
            assert!(converted.is_none(), "swap {swap}: {converted:?}");

            let (exact, exact_ivl) =
                curve_on_surface_edge(&mut k, &mut b, surface, at(0.5, 0.0), at(0.5, 1.0));
            let tol = b.edge(exact).expect("edge").tolerance;
            let iso = exact_bspline_of_edge(&k, &b, exact, exact_ivl, tol)
                .expect("answers")
                .expect("an iso curve");
            let iso_end = iso
                .evaluate_point(&k, iso.natural_interval().max())
                .expect("end");
            let edge_end = edge_curve(&b, exact)
                .expect("curve")
                .evaluate_point(&k, exact_ivl.max())
                .expect("end");
            // both at 5e11 scale: equal up to rounding at that scale
            assert!(
                iso_end.closer_than(1e-2, edge_end),
                "swap {swap}: {iso_end:?} {edge_end:?}"
            );
        }
    }

    /// WR-598 on a procedural blend, which evaluates its definition S, not its net: the iso
    /// curve is cut from the net, within the net's certified bound of S, so it is taken
    /// only while that bound is within the joined edge's tolerance (not at half the bound,
    /// nor at a NaN tolerance); the tolerance is not widened to admit it.
    #[test]
    fn wr598_iso_curve_on_a_procedural_blend_needs_its_bound_within_the_tolerance() {
        use crate::blend::fillet_section::section::GnSectionFsg;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::procedural_blend::{BlendDefinitionInput, ProceduralBlend};
        use crate::surface::surface::{Surface, SurfaceKind};
        // the plane-plane round of wr698_procedural_blend_definition.rs, bound 1e-3
        let (l, r, bound) = (10.0, 2.0, 1e-3);
        let mut k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        let bilinear = |p: [Point3; 4]| {
            BSplineSurface::create_bilinear_surface(p[0], p[1], p[2], p[3]).expect("bilinear")
        };
        let line = |a: Point3, c: Point3| BSplineCurve::create_line_segment(3, a, c).expect("line");
        let a = Surface::from(bilinear([
            o,
            Point3::new(l, 0.0, 0.0),
            Point3::new(0.0, 0.0, l),
            Point3::new(l, 0.0, l),
        ]));
        let c = Surface::from(bilinear([
            o,
            Point3::new(l, 0.0, 0.0),
            Point3::new(0.0, l, 0.0),
            Point3::new(l, l, 0.0),
        ]));
        let net = bilinear([
            o,
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        ]);
        let leader = line(Point3::new(0.0, r, r), Point3::new(l, r, r));
        let seed = line(Point3::new(0.0, r / l, 0.0), Point3::new(1.0, r / l, 0.0));
        let input = BlendDefinitionInput {
            supports: [&a, &c],
            sides: [-1.0, 1.0],
            offsets: [r, r],
            law: None,
            order: 2,
            thumbweight: 0.0,
            leader: &leader,
            seeds: [&seed, &seed],
            bound,
            chamfer: None,
        };
        let blend = ProceduralBlend::create(&k, &net, &input, |n, w| {
            GnSectionFsg::is_valid(n as usize, w)
        })
        .expect("blend");
        let surface = Surface::from(blend);
        assert!(matches!(surface.kind(), SurfaceKind::ProceduralBlend(_)));
        let mut b = Brep::new_with_infinite_region().expect("brep");
        let (e, ivl) = curve_on_surface_edge(
            &mut k,
            &mut b,
            surface,
            Point3::new(0.5, 0.0, 0.0),
            Point3::new(0.5, 1.0, 0.0),
        );
        let refused = exact_bspline_of_edge(&k, &b, e, ivl, bound / 2.0).expect("answers");
        assert!(refused.is_none(), "{refused:?}");
        assert!(exact_bspline_of_edge(&k, &b, e, ivl, f64::NAN)
            .expect("answers")
            .is_none());
        let taken = exact_bspline_of_edge(&k, &b, e, ivl, bound).expect("answers");
        assert!(taken.is_some());
    }

    /// The bound test refuses a NaN on either side and compares two finite doubles exactly.
    #[test]
    fn wr598_bound_within_tolerance_refuses_nan() {
        assert!(!bound_within_tolerance(f64::NAN, 1.0));
        assert!(!bound_within_tolerance(1e-3, f64::NAN));
        assert!(!bound_within_tolerance(f64::NAN, f64::NAN));
        assert!(bound_within_tolerance(1e-3, 1e-3));
        assert!(!bound_within_tolerance(
            1e-3,
            f64::from_bits(1e-3_f64.to_bits() - 1)
        ));
    }

    /// The Bezier curve over `points` (its degree one less than their number) on `[u0, u1]`,
    /// rational with `weights`.
    fn bezier(points: &[Point3], u0: f64, u1: f64, weights: Option<&[f64]>) -> Curve {
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};
        let ends = points.len();
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: ends - 1,
                control_points: points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[ends, ends],
                knots: &[u0, u1],
                knot_type: KnotType::Unspecified,
                weights,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// A wire edge on `survivor` (its natural interval) and a second wire edge on `deleted`
    /// (on its natural interval, starting where `at_end` says: the survivor's end or start)
    /// running on from it: the B-rep, the joint vertex, the survivor's edge and the other.
    fn two_wire_edges(
        k: &mut Kernel,
        survivor: Curve,
        deleted: Curve,
        at_end: bool,
    ) -> (Brep, VertexId, EdgeId, EdgeId) {
        use crate::topology::edge;
        let mut b = Brep::new_with_infinite_region().unwrap();
        let interval = survivor.natural_interval();
        let kept = create_wire_edge_from_curve(k, &mut b, survivor, interval).unwrap();
        let joint = if at_end {
            edge::end_vertex(&b, kept).unwrap().unwrap()
        } else {
            edge::start_vertex(&b, kept).unwrap().unwrap()
        };
        let far = deleted
            .evaluate_point(k, deleted.natural_interval().max())
            .unwrap();
        let other_interval = deleted.natural_interval();
        let region = b.infinite_region().unwrap();
        let (other, _) = plain_edit(k, &mut b, |k, b, env| {
            make_wire_edge_vertex(
                k,
                b,
                env,
                region,
                joint,
                deleted,
                other_interval,
                OrientType::Same,
                far,
            )
        })
        .unwrap();
        (b, joint, kept, other)
    }

    /// The B-rep written out, to tell it unchanged.
    fn brep_bytes(k: &Kernel, b: &Brep) -> Vec<u8> {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::topology::api_files::write_brep_to_file;
        use crate::topology::brep_data_write::FromBrepEnv;
        use crate::topology::topology::NotifyRecords;
        let env = FromBrepEnv {
            attributes: &AttributeStore::default(),
            records: &NotifyRecords::new(),
            key_of: &crate::topology::loopuse::notify_ref,
            curve_key: &|_| ObjectKey(0),
            uv_curve_key: &|_| ObjectKey(0),
            surface_key: &|_| ObjectKey(0),
        };
        write_brep_to_file(k, Some(b), &env, false).unwrap()
    }

    /// #30988: two pieces of the parabola y = x², held on [0, 1] and [5, 6] (their parameters
    /// at the joint differ), joined between curves: the longer piece's edge survives over
    /// both, its interval its curve's, from the far vertex in its own direction to the other,
    /// on the parabola throughout, its first derivative continuous, no tolerance changed.
    /// Degree 2 with 3 (the two merge into one span, no knot left) and a rational quadratic
    /// (weights 1, 2, 4: the same parabola, run unevenly) with a cubic; the joint at the
    /// survivor's start and at its end.
    #[test]
    fn two_pieces_of_one_curve_held_apart_join_between_curves() {
        use crate::topology::edge;
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        // the cubic of the parabola from x = 0 to x = `to`, on [5, 6]
        let cubic = |to: f64| {
            bezier(
                &[
                    p(0.0, 0.0),
                    p(to / 3.0, 0.0),
                    p(2.0 * to / 3.0, to * to / 3.0),
                    p(to, to * to),
                ],
                5.0,
                6.0,
                None,
            )
        };
        for (survivor, at_end, rational, ends) in [
            // x 0..2, joint at its start; the deleted x 0..-1
            (
                bezier(&[p(0.0, 0.0), p(1.0, 0.0), p(2.0, 4.0)], 0.0, 1.0, None),
                false,
                false,
                [p(-1.0, 1.0), p(2.0, 4.0)],
            ),
            // x -2..0, joint at its end; the deleted x 0..1
            (
                bezier(&[p(-2.0, 4.0), p(-1.0, 0.0), p(0.0, 0.0)], 0.0, 1.0, None),
                true,
                false,
                [p(-2.0, 4.0), p(1.0, 1.0)],
            ),
            // rational, x 0..2, joint at its start
            (
                bezier(
                    &[p(0.0, 0.0), p(1.0, 0.0), p(2.0, 4.0)],
                    0.0,
                    1.0,
                    Some(&[1.0, 2.0, 4.0]),
                ),
                false,
                true,
                [p(-1.0, 1.0), p(2.0, 4.0)],
            ),
        ] {
            let mut k = Kernel::default();
            let deleted = cubic(if at_end { 1.0 } else { -1.0 });
            let (mut b, joint, kept, other) = two_wire_edges(&mut k, survivor, deleted, at_end);
            let tolerances = |b: &Brep| {
                let mut t: Vec<f64> = b.edges().iter().map(|(_, r)| r.tolerance).collect();
                t.extend(
                    b.vertices()
                        .iter()
                        .filter(|(v, _)| *v != joint)
                        .map(|(_, r)| r.tolerance),
                );
                t
            };
            let mut before = tolerances(&b);
            // the deleted edge's tolerance goes with it
            before.remove(1);

            remove_topological_joins_between_curves(&mut k, &mut b, &[joint]).unwrap();

            assert!(b.vertex(joint).is_err() && b.edge(other).is_err());
            assert_eq!(tolerances(&b), before);
            let curve = edge_curve(&b, kept).unwrap().clone();
            let interval = b.edge(kept).unwrap().interval;
            assert_eq!(interval, curve.natural_interval());
            let start = edge::start_vertex(&b, kept).unwrap().unwrap();
            let end = edge::end_vertex(&b, kept).unwrap().unwrap();
            for (v, t, want) in [
                (start, interval.min(), ends[0]),
                (end, interval.max(), ends[1]),
            ] {
                assert!(b.vertex(v).unwrap().point.distance(want) < 1e-12);
                assert!(curve.evaluate_point(&k, t).unwrap().distance(want) < 1e-9);
            }
            for i in 0..=40 {
                let q = curve
                    .evaluate_point(&k, interval.evaluate(f64::from(i) / 40.0))
                    .unwrap();
                assert!(
                    (q.y - q.x * q.x).abs() < 1e-9 && q.z == 0.0,
                    "{q:?} off the parabola"
                );
            }
            let mut copy = curve.clone();
            let base = bspline_curve_base_mut(&mut copy).unwrap();
            let nurb = base.gw_nurb().unwrap().clone();
            let (p, knots) = (nurb.degree(), nurb.knots().to_vec());
            let inner: Vec<f64> = knots
                .iter()
                .copied()
                .filter(|&u| u > interval.min() && u < interval.max())
                .collect();
            if !rational {
                assert!(
                    inner.is_empty(),
                    "the two pieces of one span keep a knot: {knots:?}"
                );
            }
            for u in inner {
                let left = base.evaluate(u, 1, true, false).unwrap();
                let right = base.evaluate(u, 1, false, false).unwrap();
                assert!(
                    left[1].distance(right[1]) < 1e-9 * left[1].length(),
                    "C0 at {u} (degree {p})"
                );
            }
        }
    }

    /// #30988: between curves, edges must still be one curve. A line running tangent into a
    /// quarter circle (held on [5, 6]) meets it at another parameter with the tangent the
    /// vertex test asks for, but they are two curves: not joined, the B-rep as it was. Two
    /// straight edges held apart join as upstream joins them.
    #[test]
    fn between_curves_a_line_into_an_arc_is_not_joined_and_two_lines_are() {
        use crate::curve::line::Line;
        use crate::topology::edge;
        let line = |a: Point3, z: Point3| {
            let mut line = Line::from_points(a, z, 3);
            line.ensure_nurb(None).unwrap();
            Curve::from(line)
        };
        let mut k = Kernel::default();
        let arc = bezier(
            &[
                Point3::ZERO,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            ],
            5.0,
            6.0,
            Some(&[1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0]),
        );
        let (mut b, joint, _, _) = two_wire_edges(
            &mut k,
            line(Point3::new(-3.0, 0.0, 0.0), Point3::ZERO),
            arc,
            true,
        );
        assert!(vertex::is_topological_vertex_between_curves(&k, &mut b, joint).unwrap());
        let original = brep_bytes(&k, &b);
        remove_topological_joins_between_curves(&mut k, &mut b, &[joint]).unwrap();
        assert!(b.vertex(joint).is_ok());
        assert_eq!(brep_bytes(&k, &b), original);

        let (mut b, joint, kept, other) = two_wire_edges(
            &mut k,
            line(Point3::new(-3.0, 0.0, 0.0), Point3::ZERO),
            line(Point3::ZERO, Point3::new(1.0, 0.0, 0.0)),
            true,
        );
        remove_topological_joins_between_curves(&mut k, &mut b, &[joint]).unwrap();
        assert!(b.vertex(joint).is_err() && b.edge(other).is_err());
        let start = edge::start_vertex(&b, kept).unwrap().unwrap();
        let end = edge::end_vertex(&b, kept).unwrap().unwrap();
        assert_eq!(b.vertex(start).unwrap().point, Point3::new(-3.0, 0.0, 0.0));
        assert_eq!(b.vertex(end).unwrap().point, Point3::new(1.0, 0.0, 0.0));
    }

    /// #30988: the line and quarter circle of
    /// [`between_curves_a_line_into_an_arc_is_not_joined_and_two_lines_are`] met at one
    /// parameter (the line a B-spline on [0, 1], the arc on [1, 2]): still two curves, not
    /// joined, the B-rep as it was. The check is the geometry's, not the parameters'.
    #[test]
    fn between_curves_a_line_into_an_arc_at_one_parameter_is_not_joined() {
        let mut k = Kernel::default();
        let arc = bezier(
            &[
                Point3::ZERO,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            ],
            1.0,
            2.0,
            Some(&[1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0]),
        );
        let straight = bezier(&[Point3::new(-3.0, 0.0, 0.0), Point3::ZERO], 0.0, 1.0, None);
        let (mut b, joint, _, _) = two_wire_edges(&mut k, straight, arc, true);
        assert!(vertex::is_topological_vertex_between_curves(&k, &mut b, joint).unwrap());
        let original = brep_bytes(&k, &b);
        remove_topological_joins_between_curves(&mut k, &mut b, &[joint]).unwrap();
        assert!(b.vertex(joint).is_ok());
        assert_eq!(brep_bytes(&k, &b), original);
    }

    /// #30988: half the unit circle as a circle (0 to 180 degrees, ending at (-1, 0)), then the
    /// next, shorter quarter as a rational B-spline (control points (-1, 0), (-1, -1), (0, -1),
    /// weights 1, 1/sqrt 2, 1) held from the circle's last parameter on, three times as fast.
    /// They meet at one parameter, the circle does not run on over the spline, and the two are
    /// one curve there. The circle's own join takes only a circle, so the two are joined as
    /// plain B-splines: one edge from (1, 0) to (0, -1), every sample on the unit circle.
    #[test]
    fn between_curves_a_circle_and_a_spline_of_it_at_one_parameter_join() {
        use crate::topology::edge;
        let mut k = Kernel::default();
        let circle = Curve::from(
            crate::curve::ellipse::Ellipse::new_circle(
                &k,
                Point3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 180.0),
                1.0,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap(),
        );
        let t = circle.natural_interval().max();
        let spline = bezier(
            &[
                Point3::new(-1.0, 0.0, 0.0),
                Point3::new(-1.0, -1.0, 0.0),
                Point3::new(0.0, -1.0, 0.0),
            ],
            t,
            t + 3.0,
            Some(&[1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0]),
        );
        let (mut b, joint, circle_edge, spline_edge) = two_wire_edges(&mut k, circle, spline, true);
        remove_topological_joins_between_curves(&mut k, &mut b, &[joint]).unwrap();
        assert!(b.vertex(joint).is_err(), "not joined");
        let left: Vec<EdgeId> = [circle_edge, spline_edge]
            .into_iter()
            .filter(|&e| b.edge(e).is_ok())
            .collect();
        let [kept] = left.as_slice() else {
            panic!("{} edges left", left.len())
        };
        let ends = [
            edge::start_vertex(&b, *kept).unwrap().unwrap(),
            edge::end_vertex(&b, *kept).unwrap().unwrap(),
        ]
        .map(|v| b.vertex(v).unwrap().point);
        let far = [Point3::new(1.0, 0.0, 0.0), Point3::new(0.0, -1.0, 0.0)];
        assert!(
            far.iter()
                .all(|p| ends.iter().any(|q| q.distance(*p) < 1e-12)),
            "{ends:?}"
        );
        let curve = edge_curve(&b, *kept).unwrap();
        let interval = b.edge(*kept).unwrap().interval;
        for i in 0..=40 {
            let q = curve
                .evaluate_point(&k, interval.evaluate(f64::from(i) / 40.0))
                .unwrap();
            assert!(
                (q.distance(Point3::ZERO) - 1.0).abs() < 1e-9 && q.z == 0.0,
                "{q:?} off the circle"
            );
        }
    }

    /// #30988: a 3 mm line running into a tangent arc of radius 10 and length 0.01 (turning
    /// 0.001 rad from the origin about (0, 10)), the edges and vertex at tolerance 1e-5. The arc
    /// leaves the line's run by 10 (1 - cos 0.001) = 5e-6, within the gap, so the junction
    /// check lets the pair through; the B-spline join's line test would then take both for a
    /// line and join the chord. The arc is no line (its sagitta 1.25e-6 is far above the
    /// straightness test's 1e-8): refused as two curves, the B-rep as it was, whether the arc
    /// is held from the line's last parameter on or apart from it.
    #[test]
    fn between_curves_a_line_into_a_short_tangent_arc_is_not_joined_as_a_chord() {
        use crate::math::det;
        let mut k = Kernel::default();
        let (r, theta) = (10.0_f64, 0.001_f64);
        for start in [1.0, 5.0] {
            let arc = bezier(
                &[
                    Point3::ZERO,
                    Point3::new(r * det::tan(theta / 2.0), 0.0, 0.0),
                    Point3::new(r * det::sin(theta), r * (1.0 - det::cos(theta)), 0.0),
                ],
                start,
                start + 1.0,
                Some(&[1.0, det::cos(theta / 2.0), 1.0]),
            );
            let straight = bezier(&[Point3::new(-3.0, 0.0, 0.0), Point3::ZERO], 0.0, 1.0, None);
            let (mut b, joint, kept, other) = two_wire_edges(&mut k, straight, arc, true);
            for e in [kept, other] {
                b.edge_mut(e).unwrap().tolerance = 1e-5;
            }
            b.vertex_mut(joint).unwrap().tolerance = 1e-5;
            assert!(vertex::is_topological_vertex_between_curves(&k, &mut b, joint).unwrap());
            let original = brep_bytes(&k, &b);
            remove_topological_joins_between_curves(&mut k, &mut b, &[joint]).unwrap();
            assert!(
                b.vertex(joint).is_ok() && b.edge(other).is_ok(),
                "joined at {start}"
            );
            assert_eq!(brep_bytes(&k, &b), original);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
