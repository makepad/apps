
    use super::{is_no_answer, status, Error};
    use solidcore::blend::round_room::RoundRefusal;
    use solidcore::error::blend::{BlendFailure, BlendRefusal, FitKind, FitSize, NoRoomReason};
    use solidcore::error::{
        boolean::BooleanFailure, curve::CurveFailure, datum::DatumFailure,
        defeature::DefeatureFailure, fill::FillFailure, geom::GeomFailure, heal::HealFailure,
        intersect::IntersectFailure, mass::MassFailure, nurbs::NurbsFailure, offset::OffsetFailure,
        primitive::PrimitiveFailure, query::QueryFailure, surface::SurfaceFailure,
        sweep::SweepFailure, teeth::TeethFailure, threads::ThreadFailure,
        topology::TopologyFailure, Failure, Reason, SM_ERR, SM_ERR_INVALID_INPUT,
    };
    use solidcore::surface::extend::ExtendRefusal;
    use solidcore::topology::{EdgeId, FaceId, RegionId};
    use solidcore::{EntityRef, SolidError};

    const OP: &str = "op";

    /// The rule `session::answer` applied before [`is_no_answer`]: an error that stands for a
    /// status ([`SolidError::is_status_answer`]) with no certificate past its budget in its
    /// cause chain.
    fn by_status(e: &SolidError) -> bool {
        e.is_status_answer()
            && !std::iter::successors(Some(e), |e| e.cause()).any(SolidError::is_not_certified)
    }

    /// One error of every [`SolidError`] variant.
    fn one_per_variant() -> Vec<SolidError> {
        let (edge, face) = (EdgeId::from_index(3), FaceId::from_index(4));
        vec![
            SolidError::invalid_input(OP, "x"),
            SolidError::NotFound {
                operation: OP,
                entity: EntityRef::Face(face),
            },
            SolidError::Degenerate {
                operation: OP,
                entity: None,
            },
            SolidError::NotConverged {
                operation: OP,
                iterations: 9,
            },
            SolidError::UnsureRegion {
                operation: OP,
                region: RegionId::from_index(1),
            },
            SolidError::Unsupported {
                operation: OP,
                reason: "x",
            },
            SolidError::FaceTrimsUnavailable {
                operation: OP,
                entity: EntityRef::Face(face),
            },
            SolidError::Upstream {
                operation: OP,
                code: SM_ERR,
                entity: None,
            },
            SolidError::port_invariant(OP, "owner"),
            SolidError::PreparationRequired { operation: OP },
            SolidError::cancelled(OP),
            SolidError::OutOfFuel {
                operation: OP,
                spent: 11,
                limit: 10,
            },
            SolidError::FilletRefused {
                operation: OP,
                code: SM_ERR,
                entity: Some(EntityRef::Edge(edge)),
                reason: Some(NoRoomReason::RailLeavesFace),
                fit: FitSize {
                    size: 3.0,
                    edge: Some(edge),
                    kind: FitKind::Radius,
                },
            },
            Failure::new(OP, Reason::Failed("x")).into_error(),
            BlendRefusal::RoundTooSmall {
                edge,
                turn: 0.1,
                tolerance: 1e-6,
                smallest_radius: 1e-5,
            }
            .error(OP, SM_ERR_INVALID_INPUT),
            SolidError::RoundRefused {
                operation: OP,
                code: SM_ERR,
                refusal: RoundRefusal::LawRadiusUnusable {
                    at: 2.0,
                    radius: f64::INFINITY,
                },
            },
            SolidError::ExtendRefused {
                operation: OP,
                refusal: ExtendRefusal::WeightVanishes,
                distance: Some(1.0),
            },
            SolidError::DefinitionNotCertified {
                operation: OP,
                face: EntityRef::Face(face),
                eps: 1e-9,
            },
            SolidError::unported("X::y", "geom.x"),
            SolidError::MeshTopology {
                open: 1,
                nonmanifold: 0,
                inconsistent: 0,
                start: [0.0; 3],
                end: [1.0, 0.0, 0.0],
            },
        ]
    }

    /// One typed failure of every failure area ([`Reason`]), and the certificate past its
    /// budget.
    fn one_per_area() -> Vec<SolidError> {
        let typed = |reason: Reason| Failure::new(OP, reason).into_error();
        vec![
            typed(Reason::Failed("x")),
            typed(Reason::Offset(OffsetFailure::LaminaEdgeOtherSide)),
            typed(Reason::Nurbs(NurbsFailure::Knots)),
            typed(Reason::Boolean(BooleanFailure::CoincidenceUnresolved)),
            typed(Reason::Defeature(DefeatureFailure::LoopNotPlanar)),
            typed(Reason::Intersect(IntersectFailure::NotOneFoot { found: 2 })),
            typed(Reason::Primitive(PrimitiveFailure::AxisInsideFace)),
            typed(Reason::Sweep(SweepFailure::BaseCurveEndsCoincide)),
            typed(Reason::Mass(MassFailure::MeshVolumeSignUncertain)),
            typed(Reason::Heal(HealFailure::ChangesStillTracked)),
            typed(Reason::Geom(GeomFailure::BoxNotSetUp)),
            typed(Reason::Curve(CurveFailure::AuxiliaryVectorZero)),
            typed(Reason::Datum(DatumFailure::ParallelPlanes)),
            typed(Reason::Develop(
                solidcore::develop::DevelopFailure::NotExactClass,
            )),
            typed(Reason::Query(QueryFailure::BoundOverflows)),
            typed(Reason::Topology(TopologyFailure::AllocationFailed)),
            typed(Reason::Surface(SurfaceFailure::AngleNotMeasured)),
            typed(Reason::Blend(BlendFailure::BevelVertexNotFilleted)),
            typed(Reason::Blend(BlendFailure::NotCertified {
                halvings: 4,
                stations: 64,
            })),
            typed(Reason::Fill(FillFailure::NoTouchingLine)),
            typed(Reason::Teeth(TeethFailure::OutOfRange {
                what: "x",
                value: 0.0,
                above: 0.0,
                up_to: 1.0,
            })),
            typed(Reason::Threads(ThreadFailure::NotFinite { what: "x" })),
            typed(Reason::FootPastDomainEnd {
                support: 0,
                s: [0.0, 1.0],
                uv: [[0.0, 2.0], [0.0, 1.0]],
                domain: [[0.0, 1.0], [0.0, 1.0]],
            }),
            typed(Reason::EdgeOffItsFaces {
                gap: 1e-3,
                bound: 1e-4,
                tolerance: 1e-5,
            }),
            // an invalid input built as a typed failure carries a status, unlike
            // `SolidError::InvalidInput`
            Failure::new(OP, Reason::Failed("x"))
                .with_status(SM_ERR_INVALID_INPUT)
                .into_error(),
        ]
    }

    /// Each error of [`one_per_variant`] and [`one_per_area`] as the cause of a typed stage
    /// failure, one and two stages down: what the chain holds decides, not the outer error.
    fn chained(errors: &[SolidError]) -> Vec<SolidError> {
        let stage = |cause: SolidError| {
            Failure::new("stage", Reason::Failed("the stage failed"))
                .caused_by(cause)
                .into_error()
        };
        errors
            .iter()
            .flat_map(|e| [stage(e.clone()), stage(stage(e.clone()))])
            .collect()
    }

    #[test]
    fn no_answer_names_the_variants_and_answers_as_the_status_rule() {
        let mut errors = one_per_variant();
        errors.extend(one_per_area());
        errors.extend(chained(&errors.clone()));
        let (mut answers, mut not) = (0, 0);
        for e in &errors {
            assert_eq!(is_no_answer(e), by_status(e), "{e:?}");
            if is_no_answer(e) {
                answers += 1;
            } else {
                not += 1;
            }
        }
        // both sides are reached, so the equality is not a vacuous one
        assert!(answers > 0 && not > 0, "{answers} no-answers, {not} others");
    }

    #[test]
    fn a_stop_an_unported_call_or_a_spent_certificate_is_not_a_missing_answer() {
        let stage = |cause: SolidError| {
            Failure::new("stage", Reason::Failed("the stage failed"))
                .caused_by(cause)
                .into_error()
        };
        assert!(is_no_answer(&stage(SolidError::invalid_input(OP, "x"))));
        for cause in [
            SolidError::cancelled(OP),
            SolidError::OutOfFuel {
                operation: OP,
                spent: 2,
                limit: 1,
            },
            SolidError::unported("X::y", "geom.x"),
            SolidError::port_invariant(OP, "owner"),
            SolidError::blend(
                OP,
                BlendFailure::NotCertified {
                    halvings: 4,
                    stations: 64,
                },
            ),
        ] {
            assert!(!is_no_answer(&stage(cause.clone())), "{cause:?}");
        }
        // a spent certificate in the middle of the chain counts, not only at its root
        let mid = Failure::new(
            OP,
            Reason::Blend(BlendFailure::NotCertified {
                halvings: 4,
                stations: 64,
            }),
        )
        .caused_by(SolidError::invalid_input(OP, "x"))
        .into_error();
        assert!(!is_no_answer(&stage(mid.clone())), "{mid:?}");
        assert_eq!(is_no_answer(&stage(mid.clone())), by_status(&stage(mid)));
    }

    /// The two causes a caller acts on that are still a status number, and the status a caller
    /// passes on: each true of its own number alone, bare or, for a failed operation, on a blend
    /// failure, and none of a typed refusal.
    #[test]
    #[allow(deprecated)] // the predicates are tested on the variant they stand in for
    fn a_rejected_input_and_a_failed_operation_are_told_by_their_own_status() {
        let blend = |status| Error::BlendFailed {
            class: solidcore::error::ErrorKind::Failed,
            status,
            phrase: "x".into(),
        };
        for code in [SM_ERR, SM_ERR_INVALID_INPUT, 1006, 1025, -1, 0] {
            let bare = Error::Status(code);
            assert_eq!(bare.passed_status(), Some(code));
            assert_eq!(
                bare.is_input_rejected_without_reason(),
                code == SM_ERR_INVALID_INPUT
            );
            assert_eq!(bare.is_failed_operation(), code == SM_ERR);
            assert_eq!(blend(code).passed_status(), None);
            assert!(!blend(code).is_input_rejected_without_reason());
            assert_eq!(blend(code).is_failed_operation(), code == SM_ERR);
        }
        // named by where the kernel stopped, and still a failed operation
        let named = Error::NoSectorForNewEdgeuse;
        assert!(named.is_failed_operation() && !named.is_input_rejected_without_reason());
        assert_eq!(named.passed_status(), None);
        let refused = Error::Refused {
            operation: OP,
            reason: "x",
        };
        for e in [refused, Error::NoRoom, Error::NotSolid, Error::Cancelled] {
            assert_eq!(e.passed_status(), None, "{e:?}");
            assert!(!e.is_input_rejected_without_reason(), "{e:?}");
            assert!(!e.is_failed_operation(), "{e:?}");
        }
    }

    #[test]
    #[allow(deprecated)] // the predicate is tested on the variant it stands in for
    fn a_generic_kernel_failure_is_the_status_variant_and_nothing_else() {
        assert!(Error::Status(SM_ERR).is_generic_kernel_failure());
        assert!(Error::Status(SM_ERR_INVALID_INPUT).is_generic_kernel_failure());
        for e in [
            Error::Argument,
            Error::NoRoom,
            Error::Empty,
            Error::Cancelled,
            Error::Refused {
                operation: OP,
                reason: "x",
            },
        ] {
            assert!(!e.is_generic_kernel_failure(), "{e:?}");
        }
        // a status not typed yet passes through ops as one; input the kernel refuses does not
        let upstream = SolidError::Upstream {
            operation: OP,
            code: SM_ERR,
            entity: None,
        };
        assert!(status(upstream).is_generic_kernel_failure());
        assert!(!status(SolidError::invalid_input(OP, "x")).is_generic_kernel_failure());
    }

    /// The kernel's face building stopped at an edge (`NoSectorForNewEdgeuse`) is named, and is
    /// still a generic kernel failure standing for `SM_ERR`, as the bare status it replaced; a
    /// bare status stands for its own number, and a named refusal for none.
    #[test]
    #[allow(deprecated)] // the status variant's number is read through the new accessor
    fn no_sector_for_a_new_edge_use_is_named_and_stands_for_sm_err() {
        let kernel = Failure::new(
            "topology::brep::p6",
            Reason::Topology(TopologyFailure::NoSectorForNewEdgeuse),
        )
        .into_error();
        let named = status(kernel);
        assert_eq!(named, Error::NoSectorForNewEdgeuse);
        assert!(named.is_generic_kernel_failure());
        assert_eq!(named.generic_status(), Some(SM_ERR));
        assert_eq!(
            Error::Status(SM_ERR_INVALID_INPUT).generic_status(),
            Some(SM_ERR_INVALID_INPUT)
        );
        assert_eq!(Error::NoRoom.generic_status(), None);
    }

    /// The kernel's cause for a profile across its axis, and an upstream status 1025, are the
    /// axis cause, on the ops error and on the kernel error alike; no other status or variant is,
    /// a neighbouring status or a blend failure that carries 1025 included. The error stays what
    /// it was: a generic kernel failure whose message names the status.
    #[test]
    #[allow(deprecated)] // the predicate is tested on the variant it stands in for
    fn a_profile_across_its_axis_is_the_axis_cause_and_nothing_else() {
        use super::is_axis_inside_face;
        use solidcore::error::{
            ErrorKind, SM_ERR_AXIS_INSIDE_FACE, SM_ERR_LICENSE_EXPIRED, SM_ERR_NOT_CONVERGING,
        };
        let primitive = |f| Failure::new(OP, Reason::Primitive(f)).into_error();
        let upstream = |code| SolidError::Upstream {
            operation: OP,
            code,
            entity: None,
        };
        let axis = status(primitive(PrimitiveFailure::AxisInsideFace));
        assert!(axis.is_axis_inside_face(), "{axis:?}");
        assert!(axis.is_generic_kernel_failure(), "{axis:?}");
        assert_eq!(axis, Error::Status(SM_ERR_AXIS_INSIDE_FACE));
        assert_eq!(axis.to_string(), "solidcore failed (status 1025)");
        for e in [
            primitive(PrimitiveFailure::AxisInsideFace),
            upstream(SM_ERR_AXIS_INSIDE_FACE),
        ] {
            assert!(is_axis_inside_face(&e), "{e:?}");
            assert!(status(e).is_axis_inside_face());
        }
        let helix = PrimitiveFailure::HelixDeviates {
            deviation: 0.5,
            tolerance: 0.25,
        };
        for e in [
            primitive(helix),
            primitive(PrimitiveFailure::AxisNormalToProfile),
            SolidError::sm_err(OP),
            upstream(SM_ERR_LICENSE_EXPIRED),
            upstream(-1),
            SolidError::invalid_input(OP, "x"),
        ] {
            assert!(!is_axis_inside_face(&e), "{e:?}");
            assert!(!status(e).is_axis_inside_face());
        }
        let others = [
            Error::Status(SM_ERR_NOT_CONVERGING),
            Error::Status(SM_ERR_INVALID_INPUT),
            Error::Status(SM_ERR_LICENSE_EXPIRED),
            Error::Status(-1),
            Error::BlendFailed {
                class: ErrorKind::Failed,
                status: SM_ERR_AXIS_INSIDE_FACE,
                phrase: "x".into(),
            },
            Error::Argument,
            Error::Refused {
                operation: OP,
                reason: "x",
            },
        ];
        for e in others {
            assert!(!e.is_axis_inside_face(), "{e:?}");
        }
    }

    /// [`passed_status`] gives the statuses SolidCraft's `smlib::core::blend::status` passes on
    /// (its test `a_boolean_failure_from_another_operation_keeps_its_status` pins the same
    /// values, from the kernel's status tables), and nothing for what that mapping types itself.
    #[test]
    fn passed_status_is_the_status_the_consumer_passes_on() {
        use super::passed_status;
        use solidcore::error::nurbs::BSplineFailure;
        use solidcore::error::SM_ERR_AXIS_INSIDE_FACE;
        let upstream = SolidError::Upstream {
            operation: OP,
            code: SM_ERR_AXIS_INSIDE_FACE,
            entity: None,
        };
        assert_eq!(passed_status(&upstream), Some(1025));
        let boolean = |cause: Option<SolidError>| {
            let f = Failure::new(
                "boolean::merge::p3",
                Reason::Failed("a Boolean of the tree failed"),
            );
            match cause {
                Some(c) => f.caused_by(c),
                None => f,
            }
            .into_error()
        };
        assert_eq!(passed_status(&boolean(None)), Some(1001));
        let inner = SolidError::sm_err("test::inner");
        assert_eq!(passed_status(&boolean(Some(inner))), Some(1001));
        let unported = SolidError::unported("test::callee", "test.unit");
        assert_eq!(passed_status(&boolean(Some(unported))), None);
        let cancelled = SolidError::cancelled("test::callee");
        assert_eq!(passed_status(&boolean(Some(cancelled))), None);
        let intersect = |f| Failure::new("intersect::point_class", f).into_error();
        let failed = IntersectFailure::Failed("no point");
        assert_eq!(passed_status(&intersect(failed)), Some(1001));
        let missing = IntersectFailure::Missing("the face's surface");
        assert_eq!(passed_status(&intersect(missing)), Some(1006));
        let primitive = |f| Failure::new("primitive::primitive_creation::p3", f).into_error();
        let axis = PrimitiveFailure::AxisInsideFace;
        assert_eq!(passed_status(&primitive(axis)), Some(1025));
        let helix = PrimitiveFailure::HelixDeviates {
            deviation: 0.5,
            tolerance: 0.25,
        };
        assert_eq!(passed_status(&primitive(helix)), Some(1021));
        let mass = Failure::new("mass::integrator", Reason::Mass(MassFailure::StepControl));
        assert_eq!(passed_status(&mass.into_error()), Some(1001));
        let heal = Failure::new(
            "heal::stitch::p1",
            Reason::Heal(HealFailure::NotYetHealable),
        );
        assert_eq!(passed_status(&heal.into_error()), Some(1040));
        let geom = |f| Failure::new("geom::matrix", Reason::Geom(f)).into_error();
        assert_eq!(passed_status(&geom(GeomFailure::CoincidentPoints)), Some(0));
        let small = GeomFailure::ToleranceTooSmall { tolerance: 0.0 };
        assert_eq!(passed_status(&geom(small)), Some(1007));
        // one failure of each other family the consumer's tests pin (crates/smlib/src/core/blend.rs)
        let op = "nurbs::b_spline_surface::p2::BSplineSurface::split_at";
        let b_spline = Failure::new(op, NurbsFailure::BSpline(BSplineFailure::ZeroAxis));
        assert_eq!(passed_status(&b_spline.into_error()), Some(1007));
        let sweep = |w| Failure::new("sweep::topology_sweep", w).into_error();
        assert_eq!(passed_status(&sweep(SweepFailure::NullTarget)), Some(1006));
        let curve =
            |c| Failure::new("curve::curve::p2::Curve::create_by_split_curve", c).into_error();
        let missing = CurveFailure::Missing("the curve's cache");
        assert_eq!(passed_status(&curve(missing)), Some(1006));
        let query = QueryFailure::InvalidValue("a vector of zero length has no direction");
        let query = Failure::new("query::edge", query).into_error();
        assert_eq!(passed_status(&query), Some(1007));
        let topology = TopologyFailure::Inconsistent("two outer loops");
        let topology = Failure::new("topology::edge", topology).into_error();
        assert_eq!(passed_status(&topology), Some(1005));
        let surface = SurfaceFailure::OutsideDomain("the point is outside the sweep");
        let surface =
            Failure::new("surface::surface::p2::Surface::step_inversion", surface).into_error();
        assert_eq!(passed_status(&surface), Some(1020));
        let offset = |o| Failure::new("offset::offset_executive::crossing_loops", o).into_error();
        assert_eq!(
            passed_status(&offset(OffsetFailure::Inconsistent("x"))),
            Some(1005)
        );
        // the refusals of those families that replaced no status
        let cap = SweepFailure::RailPastStationCap {
            asked: 1e-6,
            reached: 1e-3,
            wires: 64,
        };
        assert_eq!(passed_status(&sweep(cap)), None);
        let floor = CurveFailure::LengthBelowFloor {
            asked: 1e-12,
            floor: 1e-10,
            pieces: 8,
        };
        assert_eq!(passed_status(&curve(floor)), None);
        let folds = OffsetFailure::Folds {
            face: FaceId::from_index(1),
            distance: 2.0,
            largest: 1.0,
            at: None,
        };
        assert_eq!(passed_status(&offset(folds)), None);
        // what the consumer types itself: a stage of another family that only failed, input the
        // kernel refuses, a refusal of what is not supported or ported, a blend failure, a stop
        let offset = Failure::new(
            "offset::offset_executive::p2",
            Reason::Failed("the offset could not be built"),
        );
        for e in [
            offset.into_error(),
            SolidError::invalid_input(OP, "x"),
            SolidError::Unsupported {
                operation: OP,
                reason: "x",
            },
            SolidError::unported("X::y", "geom.x"),
            SolidError::blend(OP, BlendFailure::BevelVertexNotFilleted),
            SolidError::cancelled(OP),
        ] {
            assert_eq!(passed_status(&e), None, "{e:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
