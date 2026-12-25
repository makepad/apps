
    use super::*;
    use solidcore::error::ErrorKind;

    /// #8509: failure to certify is not a proof of a geometric wall limit.
    #[test]
    fn an_uncertified_offset_does_not_claim_a_largest_wall() {
        for (why, cause) in [
            (
                OffsetRefusal::NotCertified { distance: -0.5 },
                "its offset by -0.5 is neither proved regular nor proved to fold",
            ),
            (
                OffsetRefusal::LoopGapUncertified,
                "a bridge across a gap in its offset's loops is not certified within tolerance",
            ),
        ] {
            assert_eq!(
                why.to_string(),
                format!("{cause}; no largest wall is certified")
            );
        }
    }

    /// A resize to `size`, which meets the refusing check itself.
    fn closed(size: f64, measure: FitMeasure, bound: Bound, edge: Option<usize>) -> Remedy {
        Remedy::Resize {
            fit: Some(Fit::closed(size, measure, bound, edge)),
        }
    }

    /// A resize to short of `size`: the refusing check passes only short of it.
    fn open(size: f64, measure: FitMeasure, bound: Bound) -> Remedy {
        Remedy::Resize {
            fit: Some(Fit::open(size, measure, bound, None)),
        }
    }

    const UNSUPPORTED: Option<Remedy> = Some(Remedy::Unsupported);
    const REPORT: Option<Remedy> = Some(Remedy::Report);
    const SOME_SIZE: Option<Remedy> = Some(Remedy::Resize { fit: None });

    fn offset(why: OffsetRefusal) -> Error {
        Error::OffsetRefused { face: Some(4), why }
    }

    /// One row per variant, in the order of the enum, and a row for each part of a payload that
    /// decides the remedy (a size named or not, a dome's, an offset's or a turn's reason).
    #[allow(deprecated)] // the status variant has a remedy too: none
    fn rows() -> Vec<(Error, Option<Remedy>)> {
        use FitMeasure::{Distance, Radius, Setback, Wall};
        let p = [1.0, 2.0, 3.0];
        vec![
            (Error::Status(INVALID_INPUT), None),
            (
                Error::Refused {
                    operation: "op",
                    reason: "why",
                },
                None,
            ),
            (
                Error::MeshReductionTriangleUncertain {
                    triangle: 1,
                    vertices: [0, 1, 2],
                },
                None,
            ),
            (
                Error::MeshReductionBoundarySeal {
                    triangle: 1,
                    vertices: [0, 1, 2],
                },
                None,
            ),
            (Error::Argument, None),
            (Error::Mesh("why".into()), None),
            (Error::Empty, None),
            // an intersection was missed: the kernel's fault
            (Error::EmptyRefuted { at: p }, REPORT),
            // an intersection was missed: the kernel's fault
            (Error::UnionLostMaterial { at: p }, REPORT),
            // an intersection was missed: the kernel's fault
            (Error::ToolMissed { at: p }, REPORT),
            (Error::NotSolid, None),
            (Error::NotSolidBecause(SolidTest::NotManifold), None),
            // a blend's "larger than its faces allow" and a bead's "no leg builds" alike
            (Error::NoRoom, None),
            (
                Error::WallLeavesNoRoom {
                    wall: 2.0,
                    needs: 3.0,
                    deepest: Some(1.0),
                    unproved: false,
                },
                SOME_SIZE,
            ),
            (Error::WallsTouch, UNSUPPORTED),
            (
                Error::TooLarge {
                    size: 1.5,
                    kind: FitKind::Distance,
                    at: Some(p),
                    face: None,
                    why: None,
                    builds: true,
                    below: None,
                },
                Some(closed(1.5, Distance, Bound::AtMost, None)),
            ),
            (
                Error::TooLarge {
                    size: 1.5,
                    kind: FitKind::Chord,
                    at: None,
                    face: None,
                    why: Some(RoomReason::BallDoesNotFit),
                    builds: false,
                    below: None,
                },
                Some(closed(1.5, FitMeasure::Chord, Bound::AtMost, None)),
            ),
            // 0: the estimate was built and refused, so no size is named
            (
                Error::TooLarge {
                    size: 0.0,
                    kind: FitKind::Radius,
                    at: None,
                    face: None,
                    why: None,
                    builds: false,
                    below: None,
                },
                SOME_SIZE,
            ),
            (
                Error::BlendNotCertified {
                    halvings: 3,
                    stations: 40,
                },
                None,
            ),
            (
                Error::WallFolds {
                    largest: Some(0.5),
                    at: Some(p),
                },
                SOME_SIZE,
            ),
            (
                Error::WallFolds {
                    largest: None,
                    at: None,
                },
                SOME_SIZE,
            ),
            (Error::Unsupported("what"), UNSUPPORTED),
            // what this kernel does not build
            (Error::SectionOpen { at: p, joint: None }, UNSUPPORTED),
            (
                Error::CornerUnsupported {
                    why: None,
                    at: None,
                },
                UNSUPPORTED,
            ),
            (
                Error::FaceClosesToPoint {
                    at: Some(p),
                    walls_gap: None,
                },
                None,
            ),
            (
                Error::FaceClosesToPoint {
                    at: Some(p),
                    walls_gap: Some(0.15),
                },
                None,
            ),
            (Error::StripEdgeLeftSharp { at: Some(p) }, SOME_SIZE),
            (Error::ChamferUnderBoss { at: Some(p) }, SOME_SIZE),
            (Error::Dome(DomeRefusal::ReverseNotSupported), UNSUPPORTED),
            (Error::Dome(DomeRefusal::NotStar), None),
            (
                Error::TurnRefused {
                    room: false,
                    why: "why".into(),
                    at: None,
                    side_edge: None,
                    least_radius: None,
                },
                UNSUPPORTED,
            ),
            (
                Error::TurnRefused {
                    room: true,
                    why: "why".into(),
                    at: None,
                    side_edge: Some(7),
                    least_radius: Some(2.0),
                },
                None,
            ),
            (Error::CornerRefused { corner: 1 }, UNSUPPORTED),
            (
                Error::RoundsCross {
                    at: vec![p],
                    fit: Some(0.75),
                },
                Some(closed(0.75, Radius, Bound::AtMost, None)),
            ),
            (
                Error::RoundsCross {
                    at: vec![p],
                    fit: None,
                },
                SOME_SIZE,
            ),
            (
                Error::TaperEndUnsupported {
                    vertex: 2,
                    lean: Some(0.1),
                },
                UNSUPPORTED,
            ),
            (Error::FacesCloseAtBothEnds, None),
            (
                Error::RoomRunsOut {
                    at: 0.5,
                    largest: 1.25,
                },
                Some(closed(1.25, Radius, Bound::AtMost, None)),
            ),
            // a size that is not finite and positive: no size builds
            (
                Error::RoomRunsOut {
                    at: 0.5,
                    largest: f64::NAN,
                },
                None,
            ),
            (Error::NoEffect, None),
            (Error::CurveDoesNotCut, None),
            (Error::NotExact, None),
            (Error::ToolStopsShort, None),
            (
                Error::BlendsNotFollowed {
                    exact: true,
                    why: "why".into(),
                },
                UNSUPPORTED,
            ),
            (
                Error::BlendsNotFollowed {
                    exact: false,
                    why: "why".into(),
                },
                None,
            ),
            (Error::DraftCutsThrough { at: p, depth: 0.2 }, SOME_SIZE),
            (
                Error::Profile(solidcore::prism::profile::ProfileRefusal::FreeForm),
                None,
            ),
            (
                Error::Declined {
                    kind: "Declined",
                    words: "why".into(),
                },
                None,
            ),
            (Error::Degenerate, None),
            (Error::UnsureRegion { region: 3 }, None),
            (
                Error::DraftCornerRefused {
                    why: crate::sweep::CornerRefusal::WallCloses,
                    at: Some(p),
                },
                SOME_SIZE,
            ),
            (
                Error::DraftCornerRefused {
                    why: crate::sweep::CornerRefusal::Apart,
                    at: None,
                },
                UNSUPPORTED,
            ),
            (
                Error::DraftCornerRefused {
                    why: crate::sweep::CornerRefusal::NotExact,
                    at: None,
                },
                UNSUPPORTED,
            ),
            (
                Error::PathUndecided {
                    piece: 1,
                    check: crate::sweep::PathCheck::Gap,
                },
                None,
            ),
            (Error::PathGap { join: 0 }, None),
            (
                Error::SectionPastCorner {
                    piece: 1,
                    reach: 3.0,
                    radius: 2.0,
                },
                SOME_SIZE,
            ),
            (Error::BoundaryGap { join: 0, gap: 0.1 }, None),
            (
                Error::NoCrossing {
                    u: 0,
                    v: 1,
                    count: 2,
                },
                None,
            ),
            (
                Error::NetworkGap {
                    u: 0,
                    v: 1,
                    gap: 0.1,
                },
                None,
            ),
            (
                Error::Boundary(
                    solidcore::nurbs::network::NetworkSurfaceRefusal::TooManyPieces {
                        curve: curve(),
                    },
                ),
                None,
            ),
            (
                Error::BoundarySource {
                    curve: curve(),
                    problem: solidcore::nurbs::network::sources::SourceRefusal::Apart,
                },
                None,
            ),
            (Error::PastTolerance { bound: 0.1 }, None),
            (
                Error::TooFar {
                    largest: Some(4.0),
                    why: ExtendRefusal::PastPole,
                },
                Some(closed(4.0, Distance, Bound::AtMost, None)),
            ),
            (
                Error::TooFar {
                    largest: None,
                    why: ExtendRefusal::Folds,
                },
                SOME_SIZE,
            ),
            (
                Error::TooFar {
                    largest: Some(0.0),
                    why: ExtendRefusal::OverATurn,
                },
                None,
            ),
            // no way out of its own, whatever its cause has
            (
                Error::LawCornerWhereItCloses {
                    edge: 3,
                    cause: Box::new(Error::EmptyRefuted { at: p }),
                },
                None,
            ),
            (
                Error::RoundTooSmall {
                    edge: 3,
                    turn: 0.01,
                    tolerance: 1e-6,
                    smallest: -1.0,
                },
                None,
            ),
            (
                Error::OffsetPastTolerance {
                    tolerance: 0.01,
                    worst: 0.02,
                },
                None,
            ),
            (
                Error::RailPastTolerance {
                    asked: 0.01,
                    reached: 0.02,
                    wires: 64,
                },
                None,
            ),
            (Error::Exception, None),
            (
                Error::Invariant {
                    class: ErrorKind::PortInvariant,
                    defect: true,
                    operation: "op",
                    reason: "why",
                },
                REPORT,
            ),
            (
                Error::Invariant {
                    class: ErrorKind::Failed,
                    defect: true,
                    operation: "op",
                    reason: "why",
                },
                REPORT,
            ),
            (
                Error::ContactUndecided {
                    other: 0,
                    lower: 0.1,
                    upper: 0.2,
                },
                None,
            ),
            (
                Error::BandFeatureLost {
                    kind: crate::blend::BandFeatureKind::Hole,
                    at: p,
                },
                None,
            ),
            (Error::Cancelled, None),
            (
                Error::OutOfFuel {
                    op: "fillet",
                    spent: 10,
                    limit: 10,
                },
                Some(Remedy::MoreFuel),
            ),
            (Error::DefinitionNotCertified { face: 2, eps: 1e-6 }, None),
            (Error::Reentered, None),
            (Error::ChangedMeanwhile, None),
            (Error::NotOneFoot { found: 2 }, None),
            (Error::AxisNormalToProfile, None),
            (Error::SectionLayersDiffer { first: 2, this: 1 }, None),
            (
                Error::LoopLeftOpen(OpenLoop::EdgeOverreaches {
                    needed: 0.1,
                    limit: 0.01,
                    edge_left_out: false,
                }),
                None,
            ),
            (
                Error::OperandSelfIntersects {
                    face_a: 24,
                    face_b: 35,
                    in_other: false,
                    at: [15.1415, -2.5903, 2.0],
                },
                None,
            ),
            // a Boolean of solids keeping faces with every region void: the kernel's fault
            (Error::ResultBoundsNoMaterial, REPORT),
            // face building stopped at an edge: a generic failure, no way out named
            (Error::NoSectorForNewEdgeuse, None),
            (Error::Record("why".into()), None),
            // a panic: the kernel's fault
            (Error::Internal("fillet: panicked".into()), REPORT),
            (Error::Unported("what"), UNSUPPORTED),
            (
                Error::EdgeNotBlendable {
                    edge: 3,
                    reason: Unblendable::Smooth,
                },
                None,
            ),
            (
                Error::ContinuesInto {
                    edge: 3,
                    continues_into: 8,
                },
                Some(Remedy::ChangeInput {
                    what: InputChange::AlsoBlend { edge: Some(8) },
                }),
            ),
            (
                Error::RoundTooSmall {
                    edge: 3,
                    turn: 0.01,
                    tolerance: 1e-6,
                    smallest: 0.2,
                },
                Some(closed(0.2, Radius, Bound::AtLeast, Some(3))),
            ),
            (
                Error::SeamMismatch {
                    edge: 3,
                    why: crate::surface_cvs::SeamMismatch::Unclamped { a: true },
                },
                None,
            ),
            (Error::EdgeLeftBehind { edge: 3 }, None),
            (
                Error::SetbackTooShort {
                    vertex: Some(1),
                    least: 2.5,
                    at: None,
                    builds: true,
                    rails_cross: None,
                },
                Some(closed(2.5, Setback, Bound::AtLeast, None)),
            ),
            // the fill's test refused it, under open corners where no patch is the corner
            (
                Error::SetbackTooShort {
                    vertex: Some(1),
                    least: 2.5,
                    at: None,
                    builds: false,
                    rails_cross: None,
                },
                Some(closed(2.5, Setback, Bound::AtLeast, None)),
            ),
            // past the rails' crossing: a setback must reach past `least`
            (
                Error::SetbackTooShort {
                    vertex: None,
                    least: 2.5,
                    at: None,
                    builds: false,
                    rails_cross: Some(2.5),
                },
                Some(open(2.5, Setback, Bound::AtLeast)),
            ),
            (
                Error::SetbackTooLong {
                    vertex: 1,
                    largest: 3.0,
                },
                Some(open(3.0, Setback, Bound::AtMost)),
            ),
            // an angle: no measure names it yet
            (
                Error::ChamferAngleTooLarge {
                    edge: 3,
                    angle: 1.2,
                    largest: 1.0,
                },
                SOME_SIZE,
            ),
            (offset(OffsetRefusal::NotCertified { distance: 1.0 }), None),
            (
                offset(OffsetRefusal::Collapses {
                    distance: -2.0,
                    radius: 1.5,
                }),
                SOME_SIZE,
            ),
            (
                offset(OffsetRefusal::WallsMeetAcross {
                    distance: 3.0,
                    largest: 2.0,
                }),
                SOME_SIZE,
            ),
            (
                offset(OffsetRefusal::LoopsCross {
                    crossing: solidcore::error::offset::LoopCrossing::LeaveNoWay,
                }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::DistanceUnresolved {
                    distance: 1e-9,
                    resolution: 1e-6,
                }),
                Some(closed(1e-6, Wall, Bound::AtLeast, None)),
            ),
            (
                offset(OffsetRefusal::ToleranceUnresolved { tolerance: 1e-14 }),
                None,
            ),
            (offset(OffsetRefusal::SeamOpened), UNSUPPORTED),
            (offset(OffsetRefusal::ExactCurveUncut), UNSUPPORTED),
            (offset(OffsetRefusal::FacesApart), UNSUPPORTED),
            (
                offset(OffsetRefusal::PastSide { largest: 0.8 }),
                Some(closed(0.8, Distance, Bound::AtMost, None)),
            ),
            (
                offset(OffsetRefusal::FaceCloses { largest: 0.4 }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::SectionOrderLost {
                    distance: 0.5,
                    limit: [0.3, 0.31],
                }),
                Some(open(0.3, Distance, Bound::AtMost)),
            ),
            // the kernel's kind `Unsupported`
            (
                offset(OffsetRefusal::DraftClosesWall { largest: 0.1 }),
                UNSUPPORTED,
            ),
            (offset(OffsetRefusal::DraftConeCloses), SOME_SIZE),
            (offset(OffsetRefusal::DraftNeutralPlanePastApex), None),
            (offset(OffsetRefusal::ReachUncertified), UNSUPPORTED),
            (offset(OffsetRefusal::LoopGapUncertified), UNSUPPORTED),
            (
                offset(OffsetRefusal::LoopGapOpen {
                    beside: Some(1),
                    off: 2e-3,
                    tolerance: 1e-3,
                }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::SideMissesFace {
                    side: Some(2),
                    vertex: Some(5),
                    clear: 0.1,
                }),
                UNSUPPORTED,
            ),
            (offset(OffsetRefusal::TangentGapUncertified), UNSUPPORTED),
            (
                offset(OffsetRefusal::FeatureOverhangsOpening { at: p }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::VoidsTouch {
                    face: Some(1),
                    at: p,
                }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::SeamIncidence {
                    face: Some(1),
                    ends: 3,
                    rims: 2,
                }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::EdgeVanishes { closes: None }),
                UNSUPPORTED,
            ),
            // a joined sheet offset's own (#32027): a smaller distance keeps the face, an edge
            // three faces share no size helps
            (
                offset(OffsetRefusal::SheetFaceVanishes { distance: -21.0 }),
                SOME_SIZE,
            ),
            (
                offset(OffsetRefusal::SheetOffsetEmpty { distance: -10.0 }),
                SOME_SIZE,
            ),
            (
                offset(OffsetRefusal::SheetNonManifold { edge: Some(2) }),
                UNSUPPORTED,
            ),
            (offset(OffsetRefusal::SheetClosedBesideOpen), UNSUPPORTED),
            (
                offset(OffsetRefusal::SheetNotJoined {
                    defect: "CurveOffSheet",
                    stage: "the closedness check (S2)",
                    cause: None,
                    edge: Some(2),
                    unextended: None,
                    unextended_operation: None,
                }),
                UNSUPPORTED,
            ),
            // stopped on the kernel's own fault (a step that failed as a defect: the block
            // 100 × 60 × 20 moved in by 10, a mitre line collapsing in S2): report it
            (
                offset(OffsetRefusal::SheetNotJoined {
                    defect: "a mitre line collapsed",
                    stage: "the raw offset surface (S2)",
                    cause: Some(ErrorKind::StageFailed),
                    edge: None,
                    unextended: None,
                    unextended_operation: None,
                }),
                REPORT,
            ),
            // stopped on a kind that is no defect (a rail missing the other face's offset)
            (
                offset(OffsetRefusal::SheetNotJoined {
                    defect: "a free corner the lamina convention could not solve",
                    stage: "the raw offset surface (S2)",
                    cause: Some(ErrorKind::Unsupported),
                    edge: None,
                    unextended: None,
                    unextended_operation: None,
                }),
                UNSUPPORTED,
            ),
            // the extension is the kernel's, not a size the caller asks
            (
                offset(OffsetRefusal::NotExtended {
                    refusal: ExtendRefusal::PastPole,
                    largest: Some(0.3),
                }),
                None,
            ),
            // the kernel's kind `Unsupported`, not a defect
            (
                offset(OffsetRefusal::Unsound {
                    what: Unsoundness::GeometryUnchecked,
                }),
                UNSUPPORTED,
            ),
            (
                offset(OffsetRefusal::Phrase {
                    class: ErrorKind::Failed,
                    defect: false,
                    phrase: "why".into(),
                }),
                None,
            ),
            // a consistency check of the kernel's own that did not hold, of kind `Failed`
            (
                offset(OffsetRefusal::Phrase {
                    class: ErrorKind::Failed,
                    defect: true,
                    phrase: "why".into(),
                }),
                REPORT,
            ),
            (
                Error::BlendFailed {
                    class: ErrorKind::FilletTooLarge,
                    status: solidcore::error::SM_ERR,
                    phrase: "why".into(),
                },
                SOME_SIZE,
            ),
            (
                Error::Datum(crate::datum::DatumRefusal::ParallelPlanes),
                None,
            ),
            (
                Error::Develop(crate::develop::DevelopRefusal {
                    face: None,
                    why: solidcore::develop::DevelopFailure::NotExactClass,
                }),
                None,
            ),
        ]
    }

    fn curve() -> solidcore::nurbs::network::CurveId {
        solidcore::nurbs::network::CurveId {
            family: solidcore::nurbs::network::Family::U,
            index: 0,
        }
    }

    /// Each variant's remedy, as its doc comment says, and no variant without a row.
    #[test]
    fn every_variant_says_what_to_do_about_it() {
        let rows = rows();
        for (e, remedy) in &rows {
            assert_eq!(e.remedy(), *remedy, "{e:?}");
        }
        let said: std::collections::HashSet<_> = rows.iter().map(|(e, _)| e.variant()).collect();
        let unsaid: Vec<_> = Error::VARIANTS
            .iter()
            .filter(|v| !said.contains(*v))
            .collect();
        assert!(unsaid.is_empty(), "add a row to `rows` for {unsaid:?}");
    }

    /// A variant that carries the kernel's kind has that kind's remedy, whatever the kind.
    #[test]
    fn a_carried_kernel_kind_gives_the_kinds_remedy() {
        for class in [
            ErrorKind::PortInvariant,
            ErrorKind::OutOfFuel,
            ErrorKind::FilletTooLarge,
            ErrorKind::TangentContinuationEnd,
            ErrorKind::RailLeavesFace,
            ErrorKind::Failed,
        ] {
            let kind = class.remedy::<usize>(None);
            let blend = Error::BlendFailed {
                class,
                status: solidcore::error::SM_ERR,
                phrase: "why".into(),
            };
            let invariant = Error::Invariant {
                class,
                defect: class.is_defect(),
                operation: "op",
                reason: "why",
            };
            let phrase = offset(OffsetRefusal::Phrase {
                class,
                defect: class.is_defect(),
                phrase: "why".into(),
            });
            for e in [blend, invariant, phrase] {
                assert_eq!(e.remedy(), kind, "{e:?}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
