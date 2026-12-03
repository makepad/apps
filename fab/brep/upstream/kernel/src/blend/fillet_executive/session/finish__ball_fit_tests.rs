
    use super::*;
    use crate::blend::fillet_geom::p1::FilletErrorType;
    use crate::error::blend::BlendFailure;
    use crate::geom::global_solver::SolverOperation;
    use crate::math::Point3;
    use crate::topology::{edge, Brep};

    const NO_ROOM: i32 = FilletErrorType::NoRoom as i32;

    fn edge_near(k: &Kernel, b: &Brep, point: [f64; 3]) -> EdgeId {
        let point = Point3::new(point[0], point[1], point[2]);
        let mut nearest = (f64::MAX, None);
        for id in p1::edges(b, None).unwrap() {
            let Some(curve) = edge::curve(b, id).unwrap() else {
                continue;
            };
            let interval = edge::interval(b, id).unwrap();
            let d = curve
                .drop_point(
                    k,
                    &interval,
                    point,
                    None,
                    1e-6,
                    None,
                    SolverOperation::Minimize,
                )
                .unwrap();
            if d.success && d.distance < nearest.0 {
                nearest = (d.distance, Some(id));
            }
        }
        assert!(nearest.0 < 2e-3, "no edge near {point:?}");
        nearest.1.unwrap()
    }

    /// The executive's error code after the round of `radius` on the r3 round's end, and its
    /// result.
    fn end_round(radius: f64) -> (i32, Result<()>) {
        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 60.0, 40.0, 20.0)
                .unwrap();
        let e = edge_near(&k, &body, [60.0, 20.0, 20.0]);
        crate::blend::fillet_executive::api::fillet_edges(&mut k, &mut body, &[e], 3.0, 1, 1, 1.0)
            .unwrap();
        // the r3 round's end arc on y = 40 (about (57, 40, 17)) and the edges tangent to it
        let h = 3.0 * core::f64::consts::FRAC_1_SQRT_2;
        let edges: Vec<_> = [
            [57.0 + h, 40.0, 17.0 + h],
            [30.0, 40.0, 20.0],
            [60.0, 40.0, 8.0],
        ]
        .into_iter()
        .map(|p| edge_near(&k, &body, p))
        .collect();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &edges, radius, 1, 1, 1.0)
            .unwrap();
        let result = session.do_fillet(&mut k);
        (session.executive.error.code, result)
    }

    #[test]
    fn a_ball_that_does_not_fit_is_no_room_before_the_corners() {
        for radius in [3.1, 7.0] {
            let (code, result) = end_round(radius);
            eprintln!("r{radius}: code {code} {result:?}");
            let Err(SolidError::FilletRefused { reason, fit, .. }) = result else {
                panic!("r{radius}: {result:?}");
            };
            assert_eq!(
                reason,
                Some(crate::blend::fillet_executive::NoRoomReason::BallDoesNotFit),
                "r{radius}"
            );
            assert!(fit.size > 0.0 && fit.size <= 3.0, "r{radius}: {}", fit.size);
            assert_eq!(code, NO_ROOM, "r{radius}: NoRoom");
        }
    }

    #[test]
    fn a_ball_that_fits_is_not_refused() {
        let (code, result) = end_round(2.0);
        result.unwrap();
        assert_ne!(code, NO_ROOM);
    }

    /// The executive's generic failure (`FILEXEC_ERR`) is a typed failure with the status,
    /// operation and (no) entity of the bare status it replaced (#13790), the fillet body not
    /// built a step of the executive failing (#19824).
    #[test]
    fn the_generic_failure_is_typed_with_its_status() {
        let e = step_failed();
        assert_eq!(e.blend_failure(), Some(&BlendFailure::ExecutiveStepFailed));
        assert_eq!(e.upstream_status(), Some(1001));
        assert_eq!(e.operation(), OP);
        assert_eq!(e.entity(), None);
        assert_eq!(refusable(&e), Some((OP, 1001, None)));
    }

    /// A fillet body whose building failed at a stage is not built, as before (the same
    /// failure, status and error info), keeping the executive's failure as its cause, which
    /// keeps the stage's error (#13790): the closed corner of a disc's rim round past its
    /// wall, without the trace reaching its rails (WR-610), whose vertex geometry fails.
    #[test]
    fn a_fillet_body_not_built_keeps_the_executives_failure() {
        let mut k = Kernel::default();
        k.fixes.fillet_trace_reaches_rails = false;
        let mut body =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 13.0, 2.0)
                .unwrap();
        let rim = p1::edges(&body, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let interval = edge::interval(&body, e).unwrap();
                let curve = edge::curve(&body, e).unwrap().unwrap();
                (0..=8).all(|i| {
                    let p = curve
                        .evaluate_point(&k, interval.evaluate(f64::from(i) / 8.0))
                        .unwrap();
                    (p.z - 2.0).abs() < 1e-9
                })
            })
            .unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &[rim], 2.5, 1, 1, 1.0)
            .unwrap();
        let e = session.do_fillet(&mut k).unwrap_err();
        let info = session.error_info().clone();
        // as before: the session's failure, its status and the corner's note
        let bare = step_failed();
        assert_eq!(e.operation(), OP, "{e:?}");
        assert_eq!(e.blend_failure(), bare.blend_failure(), "{e:?}");
        assert_eq!(e.sm_status(), Some(1001), "{e:?}");
        assert_eq!(refusable(&e), refusable(&bare), "{e:?}");
        assert_eq!(info.code, 3);
        assert_eq!(
            info.comment,
            "Fillet Corner Error: Unable to Compute Geometry"
        );
        // now keeping the executive's failure, which keeps the corner's error
        let executive = e.cause().expect("the executive's failure is kept");
        assert_eq!(
            executive.operation(),
            "blend::fillet_executive::p3",
            "{e:?}"
        );
        assert_eq!(
            executive.blend_failure(),
            Some(&BlendFailure::ExecutiveStepFailed)
        );
        assert_eq!(executive.sm_status(), Some(1001));
        let stage = executive.cause().expect("the stage's error is kept");
        assert!(!stage.is_unported_or_cancelled(), "{stage:?}");
        assert_eq!(
            e.to_string(),
            format!("{bare}; caused by {executive}"),
            "{e:?}"
        );
    }

    /// #13790: the executive's decision on a bare `Upstream` (the WR-696 refusal with a fit
    /// size) treats a typed failure that replaced the `Upstream` alike, and leaves typed
    /// failures that never stood for a status as they are.
    #[test]
    fn typed_failures_that_replaced_an_upstream_status_are_refused_alike() {
        use crate::error::replaced_upstream_samples::{native_failures, replaced_upstream};
        use crate::topology::EdgeId;
        let edge = Some(EntityRef::Edge(EdgeId::from_index(3)));
        // the refusal with a fit size
        let upstream = SolidError::Upstream {
            operation: "intersect::x",
            code: 1001,
            entity: edge,
        };
        assert_eq!(refusable(&upstream), Some(("intersect::x", 1001, edge)));
        for typed in replaced_upstream("intersect::x", 1001, edge) {
            assert_eq!(refusable(&typed), refusable(&upstream), "{typed:?}");
        }
        for native in native_failures("intersect::x", 1001) {
            assert_eq!(refusable(&native), None, "{native:?}");
        }
    }

    /// The chain `do_fillet` returns where a solver finds a vertex's corner missing: the
    /// fillet body not built, the executive's step, the missing corner (as the pyramid's
    /// unsupported apex gives it in `session.rs`), over `root`.
    fn later_failure_over(root: SolidError) -> SolidError {
        let step = keeping_cause(
            SolidError::blend(
                "blend::fillet_executive::p3",
                BlendFailure::ExecutiveStepFailed,
            ),
            root,
        );
        keeping_cause(step_failed(), step)
    }

    fn a_classification_failure() -> SolidError {
        SolidError::InvalidInput {
            operation: "topology::edgeuse::p3",
            reason: "EvaluateBinormal: face without surface",
        }
    }

    /// #19803: the error of a corner's failed classification goes to the root of the later
    /// failure's chain where that root is a solver finding a vertex's corner missing. Every
    /// error in the chain keeps its operation, reason and status; the message gains the
    /// classification's error at its end.
    #[test]
    fn a_classification_error_goes_to_the_root_of_the_later_failure() {
        let missing = SolidError::blend(
            "blend::fillet_executive::session",
            BlendFailure::FilletVertexWithoutCorner,
        );
        assert!(is_missing_corner(&missing));
        let before = later_failure_over(missing);
        let classification = a_classification_failure();
        let after = rooted_in(before.clone(), classification.clone());
        for (was, now) in std::iter::successors(Some(&before), |e| e.cause())
            .zip(std::iter::successors(Some(&after), |e| e.cause()))
        {
            assert_eq!(now.operation(), was.operation());
            assert_eq!(now.blend_failure(), was.blend_failure());
            assert_eq!(now.sm_status(), was.sm_status());
        }
        assert_eq!(after.root_cause(), &classification);
        assert_eq!(
            after
                .cause()
                .and_then(SolidError::cause)
                .and_then(SolidError::cause),
            Some(&classification)
        );
        assert_eq!(
            after.to_string(),
            format!("{before}; caused by {classification}")
        );
    }

    /// #19803: a chain whose root is no record that keeps a cause is returned as it is.
    #[test]
    fn a_classification_error_is_not_kept_under_a_root_that_keeps_none() {
        let root = SolidError::InvalidInput {
            operation: "topology::edgeuse::p3",
            reason: "EvaluateBinormal: face without surface",
        };
        let before = keeping_cause(step_failed(), root);
        let after = rooted_in(
            before.clone(),
            SolidError::blend_missing("blend::blend_corner::setback", "z"),
        );
        assert_eq!(after, before);
        assert_eq!(
            rooted_in(
                SolidError::sm_err("op"),
                SolidError::blend(OP, BlendFailure::CornerRefused)
            ),
            SolidError::sm_err("op")
        );
    }

    /// #19803: a later failure whose root is a record that could keep a cause, but is not
    /// the missing corner (another stage's failure at another edge, the same phrase in
    /// another operation, a missing corner that already keeps a cause), is returned as it
    /// is: nothing ties it to the unsupported vertex.
    #[test]
    fn a_classification_error_is_not_kept_under_an_unrelated_root() {
        let unrelated = [
            SolidError::blend_failed("blend::fillet_geom::p2::srf_srf_intersection", "w"),
            SolidError::blend_missing("blend::fillet_executive::session", "the corner"),
            SolidError::blend_missing(
                "blend::fillet_solver::p1::set_extension_flags",
                "the vertex's corner",
            ),
            keeping_cause(
                SolidError::blend_missing(
                    "blend::fillet_executive::session",
                    "the vertex's corner",
                ),
                SolidError::sm_err("op"),
            ),
            // the same with the cause the session's missing corner now has
            SolidError::blend(
                "blend::fillet_solver::p1::set_extension_flags",
                BlendFailure::FilletVertexWithoutCorner,
            ),
            keeping_cause(
                SolidError::blend(
                    "blend::fillet_executive::session",
                    BlendFailure::FilletVertexWithoutCorner,
                ),
                SolidError::sm_err("op"),
            ),
        ];
        for root in unrelated {
            let before = later_failure_over(root.clone());
            assert_eq!(
                rooted_in(before.clone(), a_classification_failure()),
                before,
                "{root:?}"
            );
            assert_eq!(rooted_in(root.clone(), a_classification_failure()), root);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
