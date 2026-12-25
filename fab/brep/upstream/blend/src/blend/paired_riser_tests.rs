
    use super::*;

    fn fixture() -> (Kernel, Brep, Vec<EdgeId>) {
        use crate::prism::profile::{Loop2, Region2};
        let mut k = Kernel {
            blend_face_log: Some(crate::blend::definition_check::BlendFaceLog::default()),
            ..Kernel::default()
        };
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let points = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 3.0),
            (12.0, 3.0),
            (12.0, 4.5),
            (0.0, 4.5),
        ];
        let vertices: Vec<_> = points.into_iter().map(|(x, y)| Point2::new(x, y)).collect();
        let region = Region2 {
            outer: Loop2 {
                segs: vertices
                    .iter()
                    .zip(vertices.iter().cycle().skip(1))
                    .map(|(&a, &b)| Seg2::Line { a, b })
                    .collect(),
            },
            holes: Vec::new(),
        };
        let body = extrude_region(&mut k, &frame, &region, 0.0, 10.0).unwrap();
        let edges: Vec<_> = p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|&e| {
                let (Some(a), Some(z)) = edge::start_end_vertices(&body, e).unwrap() else {
                    return false;
                };
                let a = body.vertex(a).unwrap().point;
                let z = body.vertex(z).unwrap().point;
                (a.x - 12.0).abs() < 1e-10
                    && (a.z - z.z).abs() > 9.0
                    && ((a.y - 3.0).abs() < 1e-10 || (a.y - 4.5).abs() < 1e-10)
            })
            .collect();
        assert_eq!(edges.len(), 2);
        (k, body, edges)
    }

    #[test]
    fn paired_riser_large_non_prism_traces_riser_once() {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::prism::profile::{Loop2, Region2};
        let mut k = Kernel::default();
        let points: Vec<_> = (0..64)
            .map(|i| {
                let angle = f64::from(i) * std::f64::consts::TAU / 64.0;
                Point2::new(20.0 * det::cos(angle), 20.0 * det::sin(angle))
            })
            .collect();
        let region = Region2 {
            outer: Loop2 {
                segs: points
                    .iter()
                    .zip(points.iter().cycle().skip(1))
                    .map(|(&a, &b)| Seg2::Line { a, b })
                    .collect(),
            },
            holes: Vec::new(),
        };
        let frame = Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        let prism = extrude_region(&mut k, &frame, &region, 0.0, 10.0).unwrap();
        // A spherical cavity destroys the uniform-prism certificate while leaving
        // all 64 outer straight edges and their planar supports intact.
        let ball = crate::primitive::api_primitives::create_sphere(
            &mut k,
            crate::math::Point3::new(0.0, 0.0, 5.0),
            0.5,
        )
        .unwrap();
        let mut body = crate::boolean::api_brep::boolean_difference(&mut k, prism, ball).unwrap();
        assert!(p1::faces(&body, None).unwrap().len() > 64);
        let edges: Vec<_> = p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .filter(|&e| {
                let (Some(a), Some(b)) = edge::start_end_vertices(&body, e).unwrap() else {
                    return false;
                };
                let a = body.vertex(a).unwrap().point;
                let b = body.vertex(b).unwrap().point;
                (a.z - b.z).abs() > 9.0
            })
            .take(2)
            .collect();
        assert_eq!(edges.len(), 2);
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &edges, 0.1, 1, 1, 0.5)
            .unwrap();
        let start = std::time::Instant::now();
        let result = session.consume_riser(&mut k);
        println!(
            "large non-prism fillet wall time: {:?} ({result:?})",
            start.elapsed()
        );
        println!(
            "large non-prism trace time: {:?}; calls: {}",
            session
                .riser_trace_times
                .iter()
                .sum::<std::time::Duration>(),
            session.riser_trace_times.len()
        );
        assert_eq!(session.riser_trace_times.len(), 1);
    }

    #[test]
    fn paired_riser_probe_errors_leave_the_ordinary_path_available() {
        let (k, mut body, edges) = fixture();
        let stale = edges[0];
        let mut empty = Brep::default();
        assert!(trace(&k, &mut empty, &[stale, stale], &[1.0, 1.0])
            .unwrap()
            .is_none());
        assert!(trace(&k, &mut body, &edges, &[1.0, 1.0]).unwrap().is_some());
    }

    #[test]
    fn paired_riser_failed_install_runs_ordinary_corners() {
        use crate::blend::fillet_executive::session::FilletSession;
        let (mut ordinary_k, mut ordinary_body, ordinary_edges) = fixture();
        let ordinary = {
            let mut session = FilletSession::new(&mut ordinary_k, &mut ordinary_body).unwrap();
            session
                .prepare_constant_radius_edges(&mut ordinary_k, &ordinary_edges, 1.0, 1, 1, 0.5)
                .unwrap();
            session.test_riser_event(None);
            session
                .create_corners(&ordinary_k, None)
                .and_then(|()| session.do_filleting(&mut ordinary_k, None))
        };
        let (mut k, mut body, edges) = fixture();
        let mut broken = trace(&k, &mut body, &edges, &[1.0, 1.0]).unwrap().unwrap();
        broken.section.hi = broken.section.lo;
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &edges, 1.0, 1, 1, 0.5)
            .unwrap();
        session.test_riser_event(Some(broken));
        session.create_corners(&k, None).unwrap();
        let result = session.do_filleting(&mut k, None);
        assert_eq!(result.is_ok(), ordinary.is_ok());
        // The ordinary path must have been entered, even when it too refuses.
        assert!(session.test_ordinary_corners_entered());
        if let Err(error) = result {
            let ordinary_error = ordinary.unwrap_err();
            assert_eq!(error.kind(), ordinary_error.kind());
            assert_eq!(error.blend_failure(), ordinary_error.blend_failure());
        }
    }

    #[test]
    fn paired_riser_failed_install_cannot_report_an_ordinary_success_as_a_pair() {
        use crate::blend::fillet_executive::session::FilletSession;
        let (mut k, mut body, edges) = fixture();
        let mut broken = trace(&k, &mut body, &edges, &[1.0, 1.0]).unwrap().unwrap();
        broken.section.hi = broken.section.lo;
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        // These small, disjoint ordinary rounds fit. Their successful fallback
        // must not masquerade as an installed paired-riser construction.
        session
            .prepare_constant_radius_edges(&mut k, &edges, 0.1, 1, 1, 0.5)
            .unwrap();
        session.test_riser_event(Some(broken));
        let error = session.consume_riser(&mut k).unwrap_err();
        assert!(matches!(
            error.blend_failure(),
            Some(crate::error::blend::BlendFailure::Defect { .. })
        ));
        assert!(session.test_ordinary_corners_entered());
    }

    /// The 1.5 mm riser is consumed by two unit rounds (2r > h).
    /// Exactly two definitions and two ledger faces follow from the two arcs,
    /// while the two caps and retained treads are ordinary prism faces.
    #[test]
    fn fillet_session_records_consumed_riser_definitions() {
        use crate::blend::fillet_executive::session::FilletSession;
        let (mut k, mut body, edges) = fixture();
        // Unequal rounds are not this shared-rail event and leave the ordinary
        // executive available; probing applicability must not consume topology.
        let count = p1::faces(&body, None).unwrap().len();
        assert!(trace(&k, &mut body, &edges, &[1.0, 0.5]).unwrap().is_none());
        assert_eq!(p1::faces(&body, None).unwrap().len(), count);
        // Simulate a generated sweep losing its axial interval. This is a
        // construction defect, even though the sweep's argument check is invalid input.
        let mut broken = trace(&k, &mut body, &edges, &[1.0, 1.0]).unwrap().unwrap();
        broken.section.hi = broken.section.lo;
        let failure = broken.install(&mut k, &mut body).unwrap_err();
        assert!(matches!(
            failure.blend_failure(),
            Some(crate::error::blend::BlendFailure::Defect { .. })
        ));
        assert_eq!(p1::faces(&body, None).unwrap().len(), count);
        {
            let mut session = FilletSession::new(&mut k, &mut body).unwrap();
            session
                .prepare_constant_radius_edges(&mut k, &edges, 1.0, 1, 1, 0.5)
                .unwrap();
            assert!(session.consume_riser(&mut k).unwrap());
        }
        assert!(p2::is_closed_manifold(&body).unwrap());
        let log = k.blend_face_log.as_ref().unwrap();
        assert_eq!(log.sessions.len(), 1);
        assert_eq!(log.sessions[0].len(), 2);
        for made in &log.sessions[0] {
            assert_eq!(
                made.kind,
                crate::blend::definition_check::BlendFaceKind::ExactRound
            );
            let surface = body.face(made.face).unwrap().surface.as_ref().unwrap();
            let crate::surface::procedural_blend::BlendRef::Exact {
                round: definition, ..
            } = surface.procedural_blend().unwrap()
            else {
                panic!("a paired round must retain its procedural definition");
            };
            definition.recertify(&k, surface).unwrap();
        }
    }

    #[test]
    fn consumed_riser_placement_is_independent_of_section_walk_direction() {
        let o = Point2::new(0.0, 0.0);
        let cases = [
            (
                Seg2::Line {
                    a: Point2::new(20.0, 3.0),
                    b: Point2::new(12.0, 3.0),
                },
                Seg2::Line {
                    a: Point2::new(12.0, 4.5),
                    b: Point2::new(0.0, 4.5),
                },
            ),
            (
                arc(
                    o,
                    11.0,
                    Point2::new(11.0, 0.0),
                    Point2::new(0.0, 11.0),
                    true,
                ),
                arc(
                    o,
                    12.5,
                    Point2::new(0.0, 12.5),
                    Point2::new(-12.5, 0.0),
                    true,
                ),
            ),
        ];
        let reflect_point = |p: Point2| Point2::new(p.x, -p.y);
        let reflect = |s: Seg2| match s {
            Seg2::Line { a, b } => Seg2::Line {
                a: reflect_point(a),
                b: reflect_point(b),
            },
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => Seg2::Arc {
                center: reflect_point(center),
                radius,
                start: -start,
                sweep: -sweep,
            },
            _ => unreachable!("line/arc fixtures"),
        };
        for (before, after) in cases {
            let (a, b) = (before.end(), after.start());
            let forward = place_with_fixed_concave_round(before, after, a, b, 1.0, 1e-10).unwrap();
            let backward = place_with_fixed_concave_round(
                reflect(after.reversed()),
                reflect(before.reversed()),
                reflect_point(b),
                reflect_point(a),
                1.0,
                1e-10,
            )
            .unwrap();
            for (left, right) in forward
                .treads
                .iter()
                .zip(backward.treads.iter().rev())
                .chain(forward.rounds.iter().zip(backward.rounds.iter().rev()))
            {
                for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    assert!(
                        left.point_at(u)
                            .distance(reflect_point(right.point_at(1.0 - u)))
                            < 1e-12
                    );
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
