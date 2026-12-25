
    use super::*;

    /// A blend certificate that spent its work budget passes every status-ignoring
    /// helper, as a cancellation does.
    #[test]
    fn a_certificate_past_its_budget_passes_every_status_filter() {
        let e = SolidError::blend(
            "t",
            blend::BlendFailure::NotCertified {
                halvings: 1,
                stations: 2,
            },
        );
        assert!(e.is_not_certified() && e.is_unported_or_cancelled());
        assert_eq!(ignored::<()>(Err(e.clone())), Err(e.clone()));
        assert_eq!(native_failure::<()>(Err(e.clone())), Err(e.clone()));
        assert_eq!(ignore_status::<()>(Err(e.clone())), Err(e.clone()));
        assert_eq!(SolidError::nl_ser("op")(e.clone()), e);
        assert_eq!(SolidError::nurbs_routine("op")(e.clone()), e);
        assert!(!SolidError::sm_err("t").is_not_certified());
    }

    /// `e` is a stage of `operation` that failed with no reason the kernel names: class
    /// [`ErrorKind::StageFailed`], a defect, keeping `status` (the one the C++ reports) for the
    /// goldens, and worded from its class.
    pub(in crate::error) fn assert_stage_failure(e: &SolidError, operation: &str, status: i32) {
        assert_eq!(e.kind(), ErrorKind::StageFailed, "{e:?}");
        assert!(e.is_defect() && !e.is_refusal() && !e.sized(), "{e:?}");
        assert_eq!(e.operation(), operation, "{e:?}");
        assert_eq!(e.sm_status(), Some(status), "{e:?}");
        assert_eq!(e.upstream_status(), Some(status), "{e:?}");
        assert!(e.is_status_answer(), "{e:?}");
        assert!(!e.is_port_failure(), "{e:?}");
        assert_eq!(e.to_string(), format!("{operation}: stage_failed"));
    }

    /// `defect` is a failure of `operation` reviewed as the kernel's fault (an area's
    /// `Defect { why }`): class [`ErrorKind::StageFailed`] (127), a defect, neither a
    /// refusal nor sized, with `status` for the goldens, read by the decisions that read a
    /// status as `twin` (the area's unreviewed failure of the same status) is, and worded
    /// `text`.
    pub(in crate::error) fn assert_defect(
        defect: &SolidError,
        twin: &SolidError,
        operation: &str,
        status: i32,
        text: &str,
    ) {
        let e = defect;
        assert_eq!(e.kind(), ErrorKind::StageFailed, "{e:?}");
        assert_eq!(e.kind().code(), 127, "{e:?}");
        assert!(e.is_defect() && !e.is_refusal() && !e.sized(), "{e:?}");
        assert_eq!(e.operation(), operation, "{e:?}");
        assert_eq!(e.sm_status(), Some(status), "{e:?}");
        assert_eq!(twin.sm_status(), Some(status), "{twin:?}");
        assert_eq!(e.upstream_status(), twin.upstream_status(), "{e:?}");
        assert_eq!(e.is_status_answer(), twin.is_status_answer(), "{e:?}");
        assert!(!e.is_port_failure(), "{e:?}");
        assert_eq!(e.to_string(), text);
    }

    /// Each `(cause, kind)`: the cause's error is of class `kind` whatever status it is
    /// recorded with, so its class is a function of the typed cause alone (#21871), and the
    /// status it is recorded with is kept for the goldens. `kind` is also the kind of the
    /// status the cause's sites record (`kind_of_status` of its comparison status),
    /// the kind it had while the kind was read from the status, so no listed cause changes
    /// kind (#25045).
    pub(in crate::error) fn assert_kind_of_cause<R>(cases: &[(R, ErrorKind)])
    where
        R: Into<Reason> + Clone + core::fmt::Debug,
    {
        for (cause, kind) in cases {
            let reason: Reason = cause.clone().into();
            assert_eq!(
                kind_of_status(reason.comparison_status()),
                *kind,
                "{cause:?}: the kind of the status its sites record"
            );
            for status in [SM_ERR, SM_ERR_INVALID_INPUT, SM_ERR_NULL_POINTER] {
                let e = Failure::new("op", cause.clone())
                    .with_status(status)
                    .into_error();
                assert_eq!(e.kind(), *kind, "{cause:?} recorded with {status}");
                assert_eq!(e.sm_status(), Some(status), "{cause:?}");
            }
        }
    }

    /// Each `(cause, kind)`: the typed cause's class is `kind` whatever status it is recorded
    /// with (#25047 audit corrections). Its sites still record the status that upstream used,
    /// so `kind_of_status` of that status need not match `kind`.
    pub(in crate::error) fn assert_reviewed_class<R>(cases: &[(R, ErrorKind)])
    where
        R: Into<Reason> + Clone + core::fmt::Debug,
    {
        for (cause, kind) in cases {
            for status in [SM_ERR, SM_ERR_INVALID_INPUT, SM_ERR_NULL_POINTER] {
                let e = Failure::new("op", cause.clone())
                    .with_status(status)
                    .into_error();
                assert_eq!(e.kind(), *kind, "{cause:?} recorded with {status}");
                assert_eq!(e.sm_status(), Some(status), "{cause:?}");
            }
        }
    }

    /// A stage failure described by a phrase ([`Reason::Failed`]) is of kind `Failed`
    /// whatever status it is recorded with, as every other cause: a failure's kind is a
    /// function of its cause alone. Its one library constructor,
    /// [`SolidError::failed_after`], records `SM_ERR`, whose kind is `Failed`.
    #[test]
    fn a_stage_failure_has_its_kind_whatever_its_status() {
        assert_kind_of_cause(&[(Reason::Failed("a stage failed"), ErrorKind::Failed)]);
        let after = SolidError::failed_after("op", "a stage failed", SolidError::sm_err("in"));
        assert_eq!(after.kind(), ErrorKind::Failed);
        assert_eq!(after.sm_status(), Some(SM_ERR));
    }

    #[test]
    fn native_failures_keep_upstream_statuses_and_propagate_port_errors() {
        assert_eq!(native_failure(Ok(3)), Ok(Some(3)));
        let native = [
            SolidError::sm_err("ray"),
            SolidError::invalid_input("ray", "native"),
            SolidError::Degenerate {
                operation: "ray",
                entity: None,
            },
            SolidError::nurbs("ray", nurbs::NurbsFailure::Numerical),
        ];
        for e in native {
            assert_eq!(native_failure::<()>(Err(e)), Ok(None));
        }
        let internal = [
            SolidError::unported("SmBrep::RayFire", "topology.brep_p2"),
            SolidError::PreparationRequired { operation: "ray" },
            SolidError::port_invariant("topology::brep_cache", "owner not in source B-rep"),
            SolidError::NotFound {
                operation: "ray",
                entity: EntityRef::Face(FaceId::from_index(4)),
            },
        ];
        for e in internal {
            // `ignored` hid the last two as an ordinary failed call.
            assert_eq!(native_failure::<()>(Err(e.clone())), Err(e));
        }
    }

    #[test]
    fn preparation_requests_are_never_ignored_or_reported_as_unported() {
        let request = SolidError::PreparationRequired { operation: "ray" };
        assert!(!request.is_unported());
        assert_eq!(ignored::<()>(Err(request.clone())), Err(request.clone()));
        assert_eq!(
            ignore_status::<()>(Err(request.clone())),
            Err(request.clone())
        );
        assert_eq!(SolidError::nl_ser("native")(request.clone()), request);
        assert_eq!(
            SolidError::nurbs_routine("native")(request.clone()),
            request
        );
    }

    #[test]
    fn sm_status_is_some_only_for_exact_upstream_statuses() {
        let f = FaceId::from_index(1);
        let cases = [
            (SolidError::sm_err("op"), Some(SM_ERR)),
            (SolidError::null_pointer("op"), Some(SM_ERR_NULL_POINTER)),
            (
                SolidError::Upstream {
                    operation: "op",
                    code: SM_ERR_INVALID_INPUT,
                    entity: Some(EntityRef::Face(f)),
                },
                Some(1007),
            ),
            (
                SolidError::Upstream {
                    operation: "op",
                    code: SM_ERR_WARNING,
                    entity: None,
                },
                Some(1023),
            ),
            (
                SolidError::nurbs("op", nurbs::NurbsFailure::Knots),
                Some(SM_ERR),
            ),
            (
                SolidError::nurbs("op", nurbs::NurbsFailure::NotConverged),
                Some(SM_ERR),
            ),
            (SolidError::invalid_input("op", "bad"), None),
            (
                SolidError::NotFound {
                    operation: "op",
                    entity: EntityRef::Face(f),
                },
                None,
            ),
            (
                SolidError::Degenerate {
                    operation: "op",
                    entity: None,
                },
                None,
            ),
            (
                SolidError::NotConverged {
                    operation: "op",
                    iterations: 3,
                },
                None,
            ),
            (
                SolidError::Unsupported {
                    operation: "op",
                    reason: "r",
                },
                None,
            ),
            (SolidError::port_invariant("op", "owner"), None),
            (SolidError::PreparationRequired { operation: "op" }, None),
            (SolidError::unported("SmX::Y", "geom.x"), None),
        ];
        for (e, status) in cases {
            assert_eq!(e.sm_status(), status, "{e:?}");
        }
    }

    #[test]
    fn port_invariant_display_and_accessors() {
        let e =
            SolidError::port_invariant("topology::brep_cache", "edge owner is not in source B-rep");
        assert_eq!(
            e.to_string(),
            "topology::brep_cache: port invariant: edge owner is not in source B-rep"
        );
        assert_eq!(e.operation(), "topology::brep_cache");
        assert_eq!(e.entity(), None);
        assert!(!e.is_unported());
        // an ignored upstream status swallows it as it did the `InvalidInput` it was
        assert_eq!(ignored::<()>(Err(e.clone())), Ok(None));
        assert_eq!(
            SolidError::nl_ser("native")(e.clone()),
            SolidError::sm_err("native")
        );
        // a B-spline method keeps it as the cause of its own failure
        let wrapped = SolidError::nurbs_routine("native")(e.clone());
        assert_eq!(wrapped.sm_status(), Some(SM_ERR));
        assert_eq!(wrapped.cause(), Some(&e));
    }

    fn walls_touch(face: Option<FaceId>) -> SolidError {
        Failure::new(
            "offset::offset_executive::crossing_loops::resolve_crossing_loops",
            offset::OffsetFailure::WallsTouch {
                face,
                contact: offset::WallContact::RunAlong,
            },
        )
        .into_error()
    }

    #[test]
    fn failures_keep_their_status_for_difftest_but_never_show_it() {
        let e = walls_touch(Some(FaceId::from_index(3)));
        assert_eq!(e.sm_status(), Some(SM_ERR_OFFSET_WALLS_TOUCH));
        assert_eq!(e.kind(), ErrorKind::OffsetWallsTouch);
        assert_eq!(e.kind().code(), 201);
        assert_eq!(e.kind().name(), "offset_walls_touch");
        assert_eq!(e.entity(), Some(EntityRef::Face(FaceId::from_index(3))));
        assert_eq!(
            e.operation(),
            "offset::offset_executive::crossing_loops::resolve_crossing_loops"
        );
        assert_eq!(
            e.to_string(),
            "offset::offset_executive::crossing_loops::resolve_crossing_loops: the loops of the \
             offset of face 3 run along one another, so the offset walls would meet there"
        );
        // a failure stands for an upstream status (#1452): ignored and handled as one
        assert_eq!(native_failure::<()>(Err(e.clone())), Ok(None));
        assert_eq!(ignored::<()>(Err(e.clone())), Ok(None));
        assert!(!e.is_unported_or_cancelled());
        assert_eq!(e.cause(), None);
        assert_eq!(e.root_cause(), &e);
        // without a face it says so
        assert_eq!(
            walls_touch(None).to_string(),
            "offset::offset_executive::crossing_loops::resolve_crossing_loops: the loops of an \
             offset face run along one another, so the offset walls would meet there"
        );
        assert_eq!(walls_touch(None).entity(), None);
    }

    #[test]
    fn a_failure_shows_the_refusal_of_the_retry_after_it_without_taking_its_class() {
        let first = walls_touch(Some(FaceId::from_index(3)));
        let retry = walls_touch(Some(FaceId::from_index(5)));
        let e = first
            .clone()
            .with_retry("with the seams turned clear", retry.clone());
        assert_eq!(
            e.to_string(),
            format!("{first}; with the seams turned clear: {retry}")
        );
        // what failed stays the first failure's: its class, status, entity and causes
        assert_eq!(e.kind(), first.kind());
        assert_eq!(e.sm_status(), first.sm_status());
        assert_eq!(e.entity(), first.entity());
        assert_eq!(e.cause(), None);
        assert_eq!(e.root_cause(), &e);
        // a retry refused with the same message adds nothing
        assert_eq!(
            first
                .clone()
                .with_retry("with the seams turned clear", first.clone()),
            first
        );
        // an error that is not a failure carries no retry
        let cancelled = SolidError::Cancelled { operation: "shell" };
        assert_eq!(
            cancelled
                .clone()
                .with_retry("with the seams turned clear", retry),
            cancelled
        );
    }

    #[test]
    fn a_generic_failure_keeps_the_stage_error_it_comes_from() {
        let stage = walls_touch(Some(FaceId::from_index(3)));
        let e = SolidError::failed_after(
            "topology::brep::local_operation::local_operation",
            "the offset of the moved faces could not be built",
            stage.clone(),
        );
        // the status upstream returns (SER(SM_ERR)), so difftest is unchanged
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(e.kind(), ErrorKind::Failed);
        assert_eq!(e.cause(), Some(&stage));
        assert_eq!(e.root_cause(), &stage);
        assert_eq!(
            e.to_string(),
            format!(
                "topology::brep::local_operation::local_operation: the offset of the moved faces \
                 could not be built; caused by {stage}"
            )
        );
        // a described failure about an entity names it
        let mut at = Failure::new("op", Reason::Failed("the section has no points"))
            .at(EntityRef::Edge(EdgeId::from_index(12)));
        at.status = SM_ERR_NOT_CONVERGING;
        let at = at.into_error();
        assert_eq!(at.to_string(), "op: the section has no points (edge 12)");
        // the kind is the cause's, whatever status the failure is recorded with
        assert_eq!(at.kind(), ErrorKind::Failed);
        assert_eq!(at.sm_status(), Some(SM_ERR_NOT_CONVERGING));
        assert_eq!(at.entity(), Some(EntityRef::Edge(EdgeId::from_index(12))));
    }

    #[test]
    fn is_port_failure_follows_the_cause_chain() {
        let unported =
            SolidError::unported("topology::brep::p1::update_vertex_edge_intervals", "u");
        assert!(unported.is_port_failure());
        // a stage that failed because a call was not ported is not a failure of the
        // operation on its input, though the error on top is a generic one
        let wrapped = SolidError::failed_after("op", "a stage failed", unported.clone());
        assert_eq!(wrapped.kind(), ErrorKind::Failed);
        assert!(wrapped.is_port_failure());
        let deeper = SolidError::failed_after("outer", "the operation failed", wrapped);
        assert!(deeper.is_port_failure());
        assert_eq!(deeper.root_cause(), &unported);
        // a chain of ordinary failures is not one, and neither is a cancellation
        let ordinary = SolidError::failed_after(
            "outer",
            "the operation failed",
            SolidError::failed_after("op", "a stage failed", SolidError::sm_err("inner")),
        );
        assert!(!ordinary.is_port_failure());
        let cancelled =
            SolidError::failed_after("op", "a stage failed", SolidError::cancelled("c"));
        assert!(!cancelled.is_port_failure());
        // the port-failure kinds on top still count
        assert!(SolidError::port_invariant("op", "broken").is_port_failure());
        assert!(!SolidError::sm_err("op").is_port_failure());
    }

    #[test]
    fn own_argument_turns_invalid_input_into_a_defect() {
        let bad = SolidError::invalid_input("callee", "value out of range");
        let owned = bad.clone().own_argument("caller", "built the argument");
        assert_eq!(owned.kind(), ErrorKind::StageFailed);
        assert!(owned.is_defect());
        assert_eq!(owned.cause(), Some(&bad));
        assert_eq!(
            SolidError::sm_err("other").own_argument("caller", "x"),
            SolidError::sm_err("other")
        );
    }

    /// An error's class is the one `is_port_failure`, `is_defect` and `is_refusal` give it, read
    /// down its cause chain: an unclassed failure over a classed one takes its class, a defect
    /// over a refusal is a refusal and a refusal over a defect a defect (the deepest classed
    /// error decides), any error over a port failure a port failure, and an error none of them
    /// classes is unclassed.
    #[test]
    fn an_errors_class_is_the_one_its_cause_chain_gives() {
        let refusal = SolidError::blend(
            "blend::op",
            blend::BlendFailure::NoRoom(blend::NoRoomReason::BallDoesNotFit),
        );
        let defect = SolidError::blend("blend::op", blend::BlendFailure::StageFailed);
        let unported = SolidError::unported("topology::callee", "u");
        let stage =
            |cause: &SolidError| SolidError::failed_after("op", "a stage failed", cause.clone());
        // a defect over a port failure: the port failure decides
        let over_unported = Failure::new("blend::op", blend::BlendFailure::StageFailed)
            .caused_by(unported.clone())
            .into_error();
        assert!(over_unported.is_defect() && over_unported.is_port_failure());
        // the deepest classed error decides between a defect and a refusal
        let defect_over_refusal = Failure::new("blend::op", blend::BlendFailure::StageFailed)
            .caused_by(refusal.clone())
            .into_error();
        let refusal_over_defect = Failure::new(
            "blend::op",
            blend::BlendFailure::NoRoom(blend::NoRoomReason::BallDoesNotFit),
        )
        .caused_by(defect.clone())
        .into_error();
        let cases = [
            (&defect_over_refusal, ErrorClass::Refusal, "refusal"),
            (&refusal_over_defect, ErrorClass::Defect, "defect"),
            (&refusal, ErrorClass::Refusal, "refusal"),
            (&stage(&refusal), ErrorClass::Refusal, "refusal"),
            (&defect, ErrorClass::Defect, "defect"),
            (&stage(&defect), ErrorClass::Defect, "defect"),
            (&unported, ErrorClass::PortFailure, "port_failure"),
            (&stage(&unported), ErrorClass::PortFailure, "port_failure"),
            (&over_unported, ErrorClass::PortFailure, "port_failure"),
            (
                &SolidError::port_invariant("op", "broken"),
                ErrorClass::PortFailure,
                "port_failure",
            ),
            (
                &SolidError::PreparationRequired { operation: "op" },
                ErrorClass::PortFailure,
                "port_failure",
            ),
            (
                &SolidError::sm_err("op"),
                ErrorClass::Unclassed,
                "unclassed",
            ),
            (
                &stage(&SolidError::sm_err("op")),
                ErrorClass::Unclassed,
                "unclassed",
            ),
            (
                &SolidError::invalid_input("op", "bad"),
                ErrorClass::Unclassed,
                "unclassed",
            ),
            (
                &SolidError::cancelled("op"),
                ErrorClass::Unclassed,
                "unclassed",
            ),
        ];
        for (e, class, name) in cases {
            assert_eq!(e.class(), class, "{e:?}");
            assert_eq!(class.name(), name);
            assert_eq!(class.to_string(), name);
            // the code of a call failing with it carries the same class, its kind and routine
            assert_eq!(
                e.failure_code("call"),
                FailureCode {
                    call: "call",
                    kind: e.kind().code(),
                    operation: e.operation(),
                    class,
                },
                "{e:?}"
            );
            assert_eq!(
                e.class() == ErrorClass::PortFailure,
                e.is_port_failure(),
                "{e:?}"
            );
            if class != ErrorClass::PortFailure {
                assert_eq!(e.class() == ErrorClass::Defect, e.is_defect(), "{e:?}");
                assert_eq!(e.class() == ErrorClass::Refusal, e.is_refusal(), "{e:?}");
            }
        }
    }

    #[test]
    fn boolean_failures_describe_the_stage_in_solidcore_terms() {
        use boolean::{BooleanFailure, BooleanStage, PlacedEntity, RelateSide};

        let face = FaceId::from_index(7);
        let cases = [
            (
                SolidError::boolean_stage_failed(
                    "boolean::topology_intersector::p1::relate",
                    BooleanStage::Relate,
                    "another entity is already related to the other one",
                ),
                "boolean::topology_intersector::p1::relate: relating the operands' entities \
                 failed: another entity is already related to the other one",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                SolidError::boolean_entity_missing(
                    "boolean::topology_intersector::p2::close_intersection_loop",
                    BooleanStage::CloseLoop,
                    "a vertex to close the loop at",
                ),
                "boolean::topology_intersector::p2::close_intersection_loop: closing an \
                 intersection loop needs a vertex to close the loop at, which the B-rep does \
                 not have",
                ErrorKind::Missing,
                SM_ERR_NULL_POINTER,
            ),
            (
                Failure::new(
                    "boolean::merge::p4::manifold_boolean",
                    BooleanFailure::SolidLeaks { face },
                )
                .into_error(),
                "boolean::merge::p4::manifold_boolean: the union deleted face 7 and the solid \
                 it bounded merged into the outside",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                SolidError::boolean_relate_conflict(
                    "boolean::topology_intersector::p1::relate",
                    RelateSide::Brep,
                    PlacedEntity::Edge(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 6.0, 0.0)),
                    PlacedEntity::Edge(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 6.0, 0.0)),
                    PlacedEntity::Edge(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 6.0, 0.5)),
                ),
                "boolean::topology_intersector::p1::relate: relating the operands' entities \
                 failed: the edge from (0, 0, 0) to (0, 6, 0) of the B-rep is related to the \
                 edge from (0, 0, 0) to (0, 6, 0) and was asked for the edge from (0, 0, 0) to \
                 (0, 6, 0.5): another entity is already related to the other one",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                SolidError::boolean_relate_conflict(
                    "boolean::topology_intersector::p1::relate",
                    RelateSide::Other,
                    PlacedEntity::Vertex(Point3::new(1.5, -2.0, 0.25)),
                    PlacedEntity::Unplaced,
                    PlacedEntity::Vertex(Point3::new(1.5, -2.0, 0.2501)),
                ),
                "boolean::topology_intersector::p1::relate: relating the operands' entities \
                 failed: the vertex at (1.5, -2, 0.25) of the other B-rep is related to an \
                 entity and was asked for the vertex at (1.5, -2, 0.2501): another entity is \
                 already related to the other one",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                SolidError::stage_failed("boolean::merge::p3", "the Boolean tree has no result"),
                "boolean::merge::p3: the Boolean tree has no result",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                SolidError::entity_missing("boolean::merge::p1", "the shell lies in no region"),
                "boolean::merge::p1: the shell lies in no region",
                ErrorKind::Failed,
                SM_ERR_NULL_POINTER,
            ),
        ];
        for (error, message, kind, status) in cases {
            assert_eq!(error.to_string(), message);
            assert_eq!(error.kind(), kind, "{error}");
            // the comparison status is unchanged, and never part of the message
            assert_eq!(error.sm_status(), Some(status), "{error}");
            let text = error.to_string();
            for forbidden in ["Sm", "NL_", "SM_ERR", "1001", "1006", "status"] {
                assert!(!text.contains(forbidden), "{forbidden} in {text}");
            }
            assert!(!error.is_port_failure());
        }
        let leak = Failure::new("op", BooleanFailure::SolidLeaks { face }).into_error();
        assert_eq!(leak.entity(), Some(EntityRef::Face(face)));
    }

    /// A round that ends where its edge runs on tangentially is refused whatever its size,
    /// and its failure, as the cause builds it, offers no size that fits.
    #[test]
    fn a_tangent_continuation_end_offers_no_size() {
        let tangent = ErrorKind::TangentContinuationEnd;
        let refused = SolidError::blend(
            "blend::op",
            blend::BlendFailure::NoRoom(blend::NoRoomReason::TangentContinuationEndUnsupported),
        );
        assert_eq!(refused.kind(), tangent);
        assert!(refused.is_refusal() && !refused.sized());
        assert_eq!(refused.fit(), None);
    }

    #[test]
    fn every_error_has_a_stable_kind() {
        let f = FaceId::from_index(1);
        let up = |code| SolidError::Upstream {
            operation: "op",
            code,
            entity: None,
        };
        let cases = [
            (
                SolidError::invalid_input("op", "bad"),
                ErrorKind::InvalidInput,
                1,
            ),
            (
                SolidError::NotFound {
                    operation: "op",
                    entity: EntityRef::Face(f),
                },
                ErrorKind::NotFound,
                2,
            ),
            (
                SolidError::Degenerate {
                    operation: "op",
                    entity: None,
                },
                ErrorKind::Degenerate,
                3,
            ),
            (
                SolidError::NotConverged {
                    operation: "op",
                    iterations: 3,
                },
                ErrorKind::NotConverged,
                4,
            ),
            (
                SolidError::Unsupported {
                    operation: "op",
                    reason: "r",
                },
                ErrorKind::Unsupported,
                5,
            ),
            (SolidError::sm_err("op"), ErrorKind::Failed, 6),
            (SolidError::null_pointer("op"), ErrorKind::Missing, 7),
            (up(SM_ERR_INVALID_INPUT), ErrorKind::InvalidInput, 1),
            (up(SM_ERR_OUTSIDE_OF_DOMAIN), ErrorKind::OutsideDomain, 8),
            (
                up(SM_ERR_NOT_WITHIN_TOLERANCE),
                ErrorKind::NotWithinTolerance,
                9,
            ),
            (up(SM_ERR_NOT_CONVERGING), ErrorKind::NotConverged, 4),
            (up(SM_ERR_BAD_INTERSECTIONS), ErrorKind::Failed, 6),
            (
                up(SM_ERR_OFFSET_WALLS_TOUCH),
                ErrorKind::OffsetWallsTouch,
                201,
            ),
            (
                up(SM_ERR_OFFSET_EDGE_VANISHES),
                ErrorKind::OffsetEdgeVanishes,
                203,
            ),
            (
                SolidError::nurbs("op", nurbs::NurbsFailure::Knots),
                ErrorKind::InvalidInput,
                1,
            ),
            (
                SolidError::nurbs("op", nurbs::NurbsFailure::NotConverged),
                ErrorKind::NotConverged,
                4,
            ),
            (
                SolidError::port_invariant("op", "owner"),
                ErrorKind::PortInvariant,
                90,
            ),
            (
                SolidError::unported("X::y", "geom.x"),
                ErrorKind::Unported,
                91,
            ),
            (SolidError::cancelled("op"), ErrorKind::Cancelled, 92),
            (
                SolidError::OutOfFuel {
                    operation: "op",
                    spent: 11,
                    limit: 10,
                },
                ErrorKind::OutOfFuel,
                95,
            ),
            (
                SolidError::PreparationRequired { operation: "op" },
                ErrorKind::PreparationRequired,
                93,
            ),
            (
                SolidError::FaceTrimsUnavailable {
                    operation: "op",
                    entity: EntityRef::Face(f),
                },
                ErrorKind::FaceTrimsUnavailable,
                94,
            ),
            (walls_touch(None), ErrorKind::OffsetWallsTouch, 201),
        ];
        for (e, kind, code) in cases {
            // #1452 in solidcore terms: only the 90s but a cancellation are port-side
            assert_eq!(
                e.is_port_failure(),
                (90..=94).contains(&code) && kind != ErrorKind::Cancelled,
                "{e:?}"
            );
            assert_eq!(e.kind(), kind, "{e:?}");
            assert_eq!(kind.code(), code, "{e:?}");
            assert_eq!(kind.to_string(), kind.name());
        }
        let edge = offset::OffsetFailure::EdgeVanishes {
            edge: Some(EdgeId::from_index(7)),
            face: None,
        };
        let e = Failure::new("op", edge).into_error();
        assert!(e.is_offset_edge_vanishes());
        assert_eq!(e.entity(), Some(EntityRef::Edge(EdgeId::from_index(7))));
        assert_eq!(e.sm_status(), Some(SM_ERR_OFFSET_EDGE_VANISHES));
        assert!(up(SM_ERR_OFFSET_EDGE_VANISHES).is_offset_edge_vanishes());
        assert!(!walls_touch(None).is_offset_edge_vanishes());
    }

    #[test]
    fn nurbs_failures_describe_the_routine_in_solidcore_terms() {
        use nurbs::NurbsFailure as N;

        // (failure, message, kind, the NL number difftest compares)
        let cases = [
            (
                N::CurveDefinition,
                "the curve's control point, knot and degree counts do not agree",
                ErrorKind::InvalidInput,
                1,
            ),
            (
                N::SurfaceDefinition,
                "the surface's control net, knot and degree counts do not agree",
                ErrorKind::InvalidInput,
                2,
            ),
            (
                N::Degree,
                "the degree is not allowed here",
                ErrorKind::InvalidInput,
                3,
            ),
            (
                N::DegreeTooHigh { given: 21, max: 16 },
                "degree 21 is above the largest degree, 16",
                ErrorKind::InvalidInput,
                3,
            ),
            (
                N::Knots,
                "the knot vector is not valid here",
                ErrorKind::InvalidInput,
                4,
            ),
            (
                N::KnotsDecrease { index: 4 },
                "the knot vector decreases at knot 4",
                ErrorKind::InvalidInput,
                4,
            ),
            (
                N::Weight,
                "a weight is not valid here",
                ErrorKind::InvalidInput,
                5,
            ),
            (
                N::WeightOutOfRange {
                    index: 1,
                    weight: -2.0,
                    min: 0.5,
                    max: 8.0,
                },
                "the weight of control point 1 is -2, outside [0.5, 8]",
                ErrorKind::InvalidInput,
                5,
            ),
            (
                N::Parameter,
                "a parameter is outside the domain",
                ErrorKind::OutsideDomain,
                6,
            ),
            (
                N::ParameterOutside {
                    parameter: 2.5,
                    lo: 0.0,
                    hi: 1.0,
                },
                "parameter 2.5 is outside the domain [0, 1]",
                ErrorKind::OutsideDomain,
                6,
            ),
            (
                N::Index,
                "an index is out of range",
                ErrorKind::InvalidInput,
                7,
            ),
            (
                N::IndexOutOfRange { index: 9, len: 4 },
                "index 9 is out of range for 4 items",
                ErrorKind::InvalidInput,
                7,
            ),
            (
                N::ZeroDerivative,
                "a derivative is zero where a direction is needed",
                ErrorKind::Degenerate,
                8,
            ),
            (
                N::Storage,
                "a buffer supplied by the caller is too small",
                ErrorKind::InvalidInput,
                9,
            ),
            (
                N::Numerical,
                "a numerical failure (a division by zero or overflow)",
                ErrorKind::Failed,
                11,
            ),
            (
                N::NotConverged,
                "the iteration did not converge",
                ErrorKind::NotConverged,
                12,
            ),
            (
                N::CallFailed,
                "a routine it calls rejected its arguments, or the direction is not handled",
                ErrorKind::Failed,
                13,
            ),
            (
                N::Input,
                "the input data is not valid",
                ErrorKind::InvalidInput,
                14,
            ),
            (
                N::Memory,
                "the memory for the result cannot be allocated",
                ErrorKind::Failed,
                15,
            ),
            (
                N::Singular,
                "the system of equations is singular",
                ErrorKind::Degenerate,
                16,
            ),
            (
                N::Geometry,
                "the geometry does not allow the operation",
                ErrorKind::Failed,
                17,
            ),
            (
                N::NoDerivativeRows,
                "the output has no row for the point itself",
                ErrorKind::InvalidInput,
                20,
            ),
            (
                N::DerivativeOrder { given: 7, max: 4 },
                "derivative order 7 is above the largest order, 4",
                ErrorKind::InvalidInput,
                20,
            ),
        ];
        for (failure, message, kind, number) in cases {
            let error = SolidError::nurbs("nurbs::knots::insert", failure);
            assert_eq!(
                error.to_string(),
                format!("nurbs::knots::insert: {message}")
            );
            assert_eq!(error.kind(), kind, "{error}");
            assert_eq!(error.operation(), "nurbs::knots::insert");
            assert_eq!(error.nurbs_failure(), Some(&failure));
            assert!(error.is_nurbs_failure());
            assert!(!error.is_port_failure());
            // the comparison hooks: the status the Sm* callers report, never the NL number
            assert_eq!(error.sm_status(), Some(SM_ERR), "{error}");
            assert_eq!(nurbs::nlib_number(&error), Some(number), "{error}");
            // no status number, NLib name or SMLib name in the message
            let text = error.to_string();
            for forbidden in ["NL_", "Nlib", "NLib", "Sm", "SM_ERR", "status"] {
                assert!(!text.contains(forbidden), "{forbidden} in {text}");
            }
        }
        // a failure that is not a NURBS one has no NL number
        assert_eq!(nurbs::nlib_number(&SolidError::sm_err("op")), None);
        assert!(!SolidError::sm_err("op").is_nurbs_failure());
        // a NURBS failure collapsed to a generic one keeps the NURBS failure as the cause
        let collapsed = SolidError::failed_after(
            "op",
            "a stage failed",
            SolidError::nurbs("inner", N::Singular),
        );
        assert!(!collapsed.is_nurbs_failure());
        assert_eq!(collapsed.root_cause().nurbs_failure(), Some(&N::Singular));
    }

    #[test]
    fn b_spline_failures_keep_the_status_their_methods_returned() {
        use nurbs::{BSplineFailure as B, NurbsFailure as N};

        // (failure, message, kind, the status the C++ method returns)
        let cases = [
            (
                B::RoutineFailed,
                "a NURBS routine it calls failed",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                B::NoNurbsForm,
                "it holds no NURBS form",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                B::Missing("the spine rail"),
                "the spine rail is missing",
                ErrorKind::Missing,
                SM_ERR_NULL_POINTER,
            ),
            (
                B::ZeroAxis,
                "the axis direction is a zero vector",
                ErrorKind::InvalidInput,
                SM_ERR_INVALID_INPUT,
            ),
            (
                B::DegreeOutside {
                    given: 1,
                    min: 2,
                    max: 17,
                },
                "degree 1 is outside [2, 17]",
                ErrorKind::InvalidInput,
                SM_ERR,
            ),
            (
                B::ParameterOutside {
                    parameter: 1.5,
                    lo: 0.0,
                    hi: 1.0,
                },
                "parameter 1.5 is outside the domain [0, 1]",
                ErrorKind::Failed,
                SM_ERR,
            ),
            (
                B::Failed("the arcs have different radii"),
                "the arcs have different radii",
                ErrorKind::Failed,
                SM_ERR,
            ),
        ];
        for (failure, message, kind, status) in cases {
            let op = "nurbs::b_spline_surface::p2::BSplineSurface::create_sphere_from_arcs";
            let error = SolidError::b_spline(op, failure);
            assert_eq!(error.to_string(), format!("{op}: {message}"));
            assert_eq!(error.operation(), op);
            assert_eq!(error.nurbs_failure(), Some(&N::BSpline(failure)));
            // the same kind and statuses as the `Upstream` the method returned before
            let before = SolidError::Upstream {
                operation: op,
                code: status,
                entity: None,
            };
            assert_eq!(error.kind(), kind, "{error}");
            assert_eq!(error.kind(), failure.kind(), "{error}");
            assert_eq!(error.sm_status(), before.sm_status(), "{error}");
            assert_eq!(error.upstream_status(), Some(status), "{error}");
            assert_eq!(error.is_port_failure(), before.is_port_failure());
            assert_eq!(error.entity(), None);
            // not an NLib routine's failure: no NL number, and no caller drops it as one
            assert_eq!(nurbs::nlib_number(&error), None);
            assert!(!error.is_nurbs_failure());
            let text = error.to_string();
            let reason = text.trim_start_matches(op);
            for forbidden in ["NL_", "Nlib", "NLib", "Sm", "SM_ERR", "status"] {
                assert!(!reason.contains(forbidden), "{forbidden} in {text}");
            }
        }
        // only `Upstream` and the B-spline failures answer with an upstream status
        assert_eq!(
            SolidError::null_pointer("op").upstream_status(),
            Some(SM_ERR_NULL_POINTER)
        );
        assert_eq!(SolidError::nurbs("op", N::Knots).upstream_status(), None);
        assert_eq!(
            SolidError::failed_after("op", "a stage failed", SolidError::sm_err("in"))
                .upstream_status(),
            None
        );
        assert_eq!(
            SolidError::invalid_input("op", "bad").upstream_status(),
            None
        );
    }

    /// A B-spline method whose NLib call fails keeps that failure as its cause, with the
    /// status `SM_ERR` it returned before; the answers no upstream status stands for pass
    /// through unwrapped, so callers (and SolidCraft through solidcore-ops) still see
    /// them at the top.
    #[test]
    fn a_failed_nurbs_routine_is_kept_as_the_cause_and_port_answers_pass_through() {
        use nurbs::{BSplineFailure as B, NurbsFailure as N};
        let op = "nurbs::b_spline_curve_n_lib::BSplineCurve::degree_reduction";
        let wrap = SolidError::nurbs_routine(op);

        let inner = SolidError::nurbs("nurbs::crv_approx::reduce_degree", N::Singular);
        let e = wrap(inner.clone());
        assert_eq!(e.nurbs_failure(), Some(&N::BSpline(B::RoutineFailed)));
        assert_eq!(e.cause(), Some(&inner));
        assert_eq!(e.root_cause().nurbs_failure(), Some(&N::Singular));
        assert_eq!(e.operation(), op);
        // what `nl_ser` gave: SM_ERR, kind Failed, no NL number, not an NLib failure
        let collapsed = SolidError::nl_ser(op)(inner.clone());
        assert_eq!(e.sm_status(), collapsed.sm_status());
        assert_eq!(e.sm_status(), Some(SM_ERR));
        assert_eq!(e.kind(), collapsed.kind());
        assert_eq!(e.upstream_status(), collapsed.upstream_status());
        assert_eq!(nurbs::nlib_number(&e), None);
        assert!(!e.is_nurbs_failure());
        assert!(!e.is_port_failure());
        assert_eq!(
            e.to_string(),
            format!(
                "{op}: a NURBS routine it calls failed; caused by \
                 nurbs::crv_approx::reduce_degree: the system of equations is singular"
            )
        );

        // any other error is kept as the cause the same way
        let invalid = SolidError::invalid_input("nurbs::knots::insert", "bad knot");
        assert_eq!(wrap(invalid.clone()).cause(), Some(&invalid));
        assert_eq!(wrap(invalid).sm_status(), Some(SM_ERR));

        // the answers no upstream status stands for come through as they are
        let passed = [
            SolidError::unported(
                "SmBSplineCurve::DegreeReduction",
                "nurbs.b_spline_curve_n_lib",
            ),
            SolidError::cancelled("nurbs::crv_approx::reduce_degree"),
            SolidError::PreparationRequired {
                operation: "nurbs::crv_approx::reduce_degree",
            },
        ];
        for p in passed {
            let out = wrap(p.clone());
            assert_eq!(out, p);
            assert_eq!(out, SolidError::nl_ser(op)(p.clone()));
            assert_eq!(out.kind(), p.kind());
            assert_eq!(out.sm_status(), None);
            assert!(out.cause().is_none());
        }
        assert!(wrap(SolidError::cancelled("x")).is_cancelled());
        assert!(wrap(SolidError::unported("SmX", "x")).is_unported());
        // a routine that failed on its input is a status answer, as the collapsed SM_ERR was
        assert!(e.is_status_answer());
        // a solidcore-side failure kept as the cause makes the method's failure one too
        // (is_port_failure follows the cause chain): it is no answer of the operation
        let port = wrap(SolidError::port_invariant("nurbs::crv_basic", "no curve"));
        assert!(port.is_port_failure());
        assert!(!port.is_status_answer());
        assert_eq!(port.sm_status(), Some(SM_ERR));
    }

    

    

    /// `is_operation_failure` names the variants without reading a status, and answers as
    /// `sm_status().is_some()` does for one error of every variant (RFC 0024 step 2d).
    #[test]
    fn an_operation_failure_is_one_of_the_variants_that_carried_a_status() {
        use crate::blend::round_room::RoundRefusal;
        use crate::error::blend::{BlendRefusal, FitKind, FitSize, NoRoomReason};
        use crate::surface::extend::ExtendRefusal;

        let (op, edge, face) = ("op", EdgeId::from_index(3), FaceId::from_index(4));
        let failures = [
            SolidError::Upstream {
                operation: op,
                code: SM_ERR,
                entity: None,
            },
            SolidError::FilletRefused {
                operation: op,
                code: SM_ERR,
                entity: Some(EntityRef::Edge(edge)),
                reason: Some(NoRoomReason::RailLeavesFace),
                fit: FitSize {
                    size: 3.0,
                    edge: Some(edge),
                    kind: FitKind::Radius,
                },
            },
            BlendRefusal::RoundTooSmall {
                edge,
                turn: 0.1,
                tolerance: 1e-6,
                smallest_radius: 1e-5,
            }
            .error(op, SM_ERR_INVALID_INPUT),
            SolidError::RoundRefused {
                operation: op,
                code: SM_ERR,
                refusal: RoundRefusal::LawRadiusUnusable {
                    at: 2.0,
                    radius: f64::INFINITY,
                },
            },
            Failure::new(op, offset::OffsetFailure::Failed("x")).into_error(),
            // an offset refusal that replaced no status
            Failure::new(op, offset::OffsetFailure::LaminaEdgeOtherSide).into_error(),
        ];
        let others = [
            SolidError::invalid_input(op, "x"),
            SolidError::NotFound {
                operation: op,
                entity: EntityRef::Face(face),
            },
            SolidError::Degenerate {
                operation: op,
                entity: None,
            },
            SolidError::NotConverged {
                operation: op,
                iterations: 9,
            },
            SolidError::UnsureRegion {
                operation: op,
                region: RegionId::from_index(1),
            },
            SolidError::Unsupported {
                operation: op,
                reason: "x",
            },
            SolidError::FaceTrimsUnavailable {
                operation: op,
                entity: EntityRef::Face(face),
            },
            SolidError::port_invariant(op, "owner"),
            SolidError::PreparationRequired { operation: op },
            SolidError::cancelled(op),
            SolidError::OutOfFuel {
                operation: op,
                spent: 11,
                limit: 10,
            },
            SolidError::ExtendRefused {
                operation: op,
                refusal: ExtendRefusal::WeightVanishes,
                distance: Some(1.0),
            },
            SolidError::DefinitionNotCertified {
                operation: op,
                face: EntityRef::Face(face),
                eps: 1e-9,
            },
            SolidError::unported("X::y", "geom.x"),
        ];
        for e in &failures {
            assert!(e.is_operation_failure(), "{e:?}");
            assert!(e.sm_status().is_some(), "{e:?}");
        }
        for e in &others {
            assert!(!e.is_operation_failure(), "{e:?}");
            assert_eq!(e.sm_status(), None, "{e:?}");
        }
    }

    /// `is_failed_routine` names, without reading a status, the errors `upstream_status()`
    /// gave a status before it read it through the predicate: `Upstream`, and a `Failed`
    /// whose reason replaced an `Upstream` site. One error per variant and per reason (a
    /// sweep, curve and offset cause on each side of its own predicate; every blend cause
    /// replaced a status), and `upstream_status()` is the status exactly for those (RFC 0024
    /// step 2d).
    #[test]
    fn a_failed_routine_is_what_upstream_status_reads() {
        use crate::blend::round_room::RoundRefusal;
        use crate::error::blend::{BlendRefusal, FitKind, FitSize};
        use crate::surface::extend::ExtendRefusal;

        let (op, edge, face) = ("op", EdgeId::from_index(3), FaceId::from_index(4));
        let failed = |reason: Reason| Failure::new(op, reason).into_error();
        let routines = [
            SolidError::Upstream {
                operation: op,
                code: SM_ERR_INVALID_INPUT,
                entity: None,
            },
            failed(nurbs::NurbsFailure::BSpline(nurbs::BSplineFailure::ArcKindUnsupported).into()),
            failed(intersect::IntersectFailure::AbstractLocalSolver.into()),
            failed(primitive::PrimitiveFailure::AxisInsideFace.into()),
            failed(mass::MassFailure::EdgeCurveSingular.into()),
            failed(heal::HealFailure::ChangesStillTracked.into()),
            failed(geom::GeomFailure::BoxNotSetUp.into()),
            failed(query::QueryFailure::BoundOverflows.into()),
            failed(topology::TopologyFailure::AbsorbedCurveAtNoFiniteDistance.into()),
            failed(surface::SurfaceFailure::AltCachesFull.into()),
            failed(sweep::SweepFailure::BaseCurveEndsCoincide.into()),
            failed(curve::CurveFailure::AuxiliaryVectorZero.into()),
            failed(offset::OffsetFailure::Failed("x").into()),
            failed(blend::BlendFailure::Failed("x").into()),
        ];
        let others = [
            failed(Reason::Failed("x")),
            failed(nurbs::NurbsFailure::Knots.into()),
            failed(boolean::BooleanFailure::CoincidenceUnresolved.into()),
            failed(defeature::DefeatureFailure::LoopNotPlanar.into()),
            failed(datum::DatumFailure::ParallelPlanes.into()),
            failed(develop::DevelopFailure::NotExactClass.into()),
            failed(fill::FillFailure::NoTouchingLine.into()),
            failed(
                teeth::TeethFailure::OutOfRange {
                    what: "module",
                    value: -1.0,
                    above: 0.0,
                    up_to: 100.0,
                }
                .into(),
            ),
            failed(threads::ThreadFailure::NotFinite { what: "diameter" }.into()),
            failed(Reason::FootPastDomainEnd {
                support: 0,
                s: [0.0, 1.0],
                uv: [[0.0, 1.0], [0.0, 1.0]],
                domain: [[0.0, 0.5], [0.0, 1.0]],
            }),
            failed(Reason::EdgeOffItsFaces {
                gap: 1e-3,
                bound: 1e-4,
                tolerance: 1e-6,
            }),
            failed(sweep::SweepFailure::LoftEndAngle { end: 0, angle: 2.0 }.into()),
            failed(curve::CurveFailure::OffsetCurveOutsideModel.into()),
            failed(offset::OffsetFailure::FacesApart { face }.into()),
            SolidError::FilletRefused {
                operation: op,
                code: SM_ERR,
                entity: Some(EntityRef::Edge(edge)),
                reason: None,
                fit: FitSize {
                    size: 3.0,
                    edge: Some(edge),
                    kind: FitKind::Radius,
                },
            },
            BlendRefusal::RoundTooSmall {
                edge,
                turn: 0.1,
                tolerance: 1e-6,
                smallest_radius: 1e-5,
            }
            .error(op, SM_ERR_INVALID_INPUT),
            SolidError::RoundRefused {
                operation: op,
                code: SM_ERR,
                refusal: RoundRefusal::LawRadiusUnusable {
                    at: 2.0,
                    radius: f64::INFINITY,
                },
            },
            SolidError::invalid_input(op, "x"),
            SolidError::MeshTopology {
                open: 1,
                nonmanifold: 0,
                inconsistent: 0,
                start: [0.0; 3],
                end: [1.0, 0.0, 0.0],
            },
            SolidError::NotFound {
                operation: op,
                entity: EntityRef::Face(face),
            },
            SolidError::Degenerate {
                operation: op,
                entity: None,
            },
            SolidError::NotConverged {
                operation: op,
                iterations: 9,
            },
            SolidError::UnsureRegion {
                operation: op,
                region: RegionId::from_index(1),
            },
            SolidError::Unsupported {
                operation: op,
                reason: "x",
            },
            SolidError::FaceTrimsUnavailable {
                operation: op,
                entity: EntityRef::Face(face),
            },
            SolidError::port_invariant(op, "owner"),
            SolidError::PreparationRequired { operation: op },
            SolidError::cancelled(op),
            SolidError::OutOfFuel {
                operation: op,
                spent: 11,
                limit: 10,
            },
            SolidError::ExtendRefused {
                operation: op,
                refusal: ExtendRefusal::WeightVanishes,
                distance: Some(1.0),
            },
            SolidError::DefinitionNotCertified {
                operation: op,
                face: EntityRef::Face(face),
                eps: 1e-9,
            },
            SolidError::unported("X::y", "geom.x"),
        ];
        for e in &routines {
            assert!(e.is_failed_routine(), "{e:?}");
            assert!(e.sm_status().is_some(), "{e:?}");
            assert_eq!(e.upstream_status(), e.sm_status(), "{e:?}");
        }
        for e in &others {
            assert!(!e.is_failed_routine(), "{e:?}");
            assert_eq!(e.upstream_status(), None, "{e:?}");
        }
    }

    /// A round or blend refusal keeps its class whatever status it carries.
    #[test]
    fn a_round_refusal_has_its_class_whatever_its_status() {
        use crate::blend::round_room::RoundRefusal;
        use crate::error::blend::BlendRefusal;

        let refusal = RoundRefusal::LawRadiusUnusable {
            at: 2.0,
            radius: f64::INFINITY,
        };
        assert_eq!(refusal.kind(), ErrorKind::InvalidInput);
        assert_eq!(
            crate::blend::round_room::refused("op", refusal.clone()).kind(),
            ErrorKind::InvalidInput
        );
        for code in [SM_ERR, SM_ERR_INVALID_INPUT, SM_ERR_NULL_POINTER] {
            let e = SolidError::RoundRefused {
                operation: "op",
                code,
                refusal: refusal.clone(),
            };
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{code}");
            assert_eq!(e.sm_status(), Some(code));
        }

        let blend = BlendRefusal::SetbackTooShort {
            vertex: VertexId::from_index(1),
            least: 0.5,
            why: blend::SetbackTooShortWhy::ConvexFill,
        };
        assert_eq!(blend.kind(), ErrorKind::SetbackTooShort);
        for code in [SM_ERR, SM_ERR_INVALID_INPUT] {
            let e = SolidError::BlendRefused {
                operation: "blend::op",
                code,
                refusal: blend,
            };
            assert_eq!(e.kind(), ErrorKind::SetbackTooShort, "{code}");
        }
    }

    #[test]
    fn offset_refusals_name_their_entities_and_statuses() {
        use offset::{LoopCrossing, OffsetFailure};
        let face = FaceId::from_index(4);
        let folds = OffsetFailure::Folds {
            face,
            distance: -11.0,
            largest: 10.0,
            at: None,
        };
        assert_eq!(folds.comparison_status(), SM_ERR);
        assert_eq!(folds.kind(), ErrorKind::OffsetFolds);
        assert_eq!(folds.entity(), Some(EntityRef::Face(face)));
        assert_eq!(
            folds.to_string(),
            "the offset of face 4 by -11 folds: the wall is thicker than a radius of curvature \
             of the face on that side (the largest wall that works is 10)"
        );
        let cross = OffsetFailure::LoopsCross {
            face: None,
            crossing: LoopCrossing::ThreeAtOnePoint,
        };
        assert_eq!(cross.comparison_status(), SM_ERR_BAD_INTERSECTIONS);
        assert_eq!(cross.entity(), None);
        assert_eq!(cross.on_face(face).entity(), Some(EntityRef::Face(face)));
        assert_eq!(
            cross.on_face(face).to_string(),
            "the loops of the offset of face 4 cross in a way the offset cannot resolve: three \
             loops cross at one point"
        );
        // a face already named, or an edge, is kept
        let other = FaceId::from_index(9);
        assert_eq!(cross.on_face(face).on_face(other), cross.on_face(face));
        let edge = OffsetFailure::EdgeVanishes {
            edge: Some(EdgeId::from_index(2)),
            face: None,
        };
        assert_eq!(edge.on_face(face), edge);
        assert_eq!(
            OffsetFailure::EdgeVanishes {
                edge: None,
                face: None
            }
            .on_face(face)
            .to_string(),
            "the offset moves a vertex of an edge of face 4 to or past the edge's other end: the \
             edge would vanish, a change of topology the offset does not make"
        );
    }

    #[test]
    fn display_includes_operation_and_entity() {
        let e = SolidError::NotFound {
            operation: "topology::Brep::face",
            entity: EntityRef::Face(FaceId::from_index(7)),
        };
        assert_eq!(e.to_string(), "topology::Brep::face: face 7 not found");
        assert_eq!(e.operation(), "topology::Brep::face");
        assert_eq!(e.entity(), Some(EntityRef::Face(FaceId::from_index(7))));

        let d = SolidError::Degenerate {
            operation: "op",
            entity: None,
        };
        assert_eq!(d.to_string(), "op: degenerate geometry");

        let u = SolidError::Unported {
            upstream: "SmCurve::Evaluate",
            unit: "geom.curve",
        };
        assert_eq!(
            u.to_string(),
            "unported: upstream `SmCurve::Evaluate` (unit geom.curve) is not ported yet"
        );
        assert_eq!(u.operation(), "SmCurve::Evaluate");
        assert_eq!(u.entity(), None);

        let c = SolidError::cancelled("boolean::merge::p4::manifold_boolean");
        assert!(c.is_cancelled());
        assert!(!c.is_unported());
        assert!(c.is_unported_or_cancelled());
        assert_eq!(c.sm_status(), None);
        assert_eq!(c.operation(), "boolean::merge::p4::manifold_boolean");
        assert_eq!(c.entity(), None);
        assert_eq!(
            c.to_string(),
            "operation cancelled in boolean::merge::p4::manifold_boolean"
        );
        assert_eq!(ignored::<()>(Err(c.clone())), Err(c.clone()));
        assert_eq!(ignore_status::<()>(Err(c.clone())), Err(c.clone()));
        assert_eq!(native_failure::<()>(Err(c.clone())), Err(c.clone()));
        assert_eq!(SolidError::nl_ser("native")(c.clone()), c);
        assert_eq!(SolidError::nurbs_routine("native")(c.clone()), c);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
