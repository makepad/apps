
    use super::*;
    use crate::error::SM_ERR_OUTSIDE_OF_DOMAIN;
    use crate::topology::VertexuseId;
    use crate::SolidError;

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn topology_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_reviewed_class(&[
            (
                TopologyFailure::RadialFaceWithoutSurface,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::RadialRimWithoutEdge,
                ErrorKind::InvalidInput,
            ),
            (TopologyFailure::UvTrimCurveNotMade, ErrorKind::Failed),
        ]);
        crate::error::tests::assert_kind_of_cause(&[
            (TopologyFailure::BinormalStaysZero, ErrorKind::Failed),
            (TopologyFailure::CoincidenceUndecided, ErrorKind::Failed),
            (TopologyFailure::EdgeNotSplit, ErrorKind::Failed),
            (TopologyFailure::EdgeUseNotClassified, ErrorKind::Failed),
            (TopologyFailure::FacesNotCopiedOnce, ErrorKind::Failed),
            (TopologyFailure::Failed("x"), ErrorKind::Failed),
            (TopologyFailure::GatheredBothSides, ErrorKind::Failed),
            (TopologyFailure::Inconsistent("x"), ErrorKind::Failed),
            (TopologyFailure::InvalidValue("x"), ErrorKind::InvalidInput),
            (TopologyFailure::IsoLineNotMade, ErrorKind::Failed),
            (
                TopologyFailure::JoinedVertexReaches {
                    needed: 1e-3,
                    fits_below: Some(1e-4),
                },
                ErrorKind::Failed,
            ),
            (TopologyFailure::LoopSplitFaceEarly, ErrorKind::Failed),
            (TopologyFailure::LoopSplitNoFace, ErrorKind::Failed),
            (TopologyFailure::MergedGroupNotOneFace, ErrorKind::Failed),
            (TopologyFailure::Missing("x"), ErrorKind::Missing),
            (TopologyFailure::NoClassifiablePoint, ErrorKind::Failed),
            (TopologyFailure::NoFootOnSurface, ErrorKind::Failed),
            (TopologyFailure::NoInteriorPoint, ErrorKind::Failed),
            (TopologyFailure::NoIsoLineCrossesFace, ErrorKind::Failed),
            (TopologyFailure::NoMatingCurve, ErrorKind::Failed),
            (TopologyFailure::NoRadialCandidate, ErrorKind::Failed),
            (TopologyFailure::NoRadialSector, ErrorKind::Failed),
            (TopologyFailure::NoRadialSectorBetween, ErrorKind::Failed),
            (TopologyFailure::NoSampleOnSurface, ErrorKind::Failed),
            (TopologyFailure::NoSectorForNewEdgeuse, ErrorKind::Failed),
            (TopologyFailure::NoStepInsideInterval, ErrorKind::Failed),
            (TopologyFailure::OutOfMemory("x"), ErrorKind::Failed),
            (TopologyFailure::RadialCapWithoutPlane, ErrorKind::Failed),
            (TopologyFailure::RadialRimsNotAnnulus, ErrorKind::Failed),
            (TopologyFailure::RadialRimsNotEllipses, ErrorKind::Failed),
            (TopologyFailure::RadialRimsOffEndPlane, ErrorKind::Failed),
            (TopologyFailure::RadialSweepNotOutward, ErrorKind::Failed),
            (TopologyFailure::RayFoundNoRegion, ErrorKind::Failed),
            (TopologyFailure::SeamSplitFailed, ErrorKind::Failed),
            (TopologyFailure::SectionPlaneNotMade, ErrorKind::Failed),
            (TopologyFailure::SheetReoriented, ErrorKind::Failed),
            (TopologyFailure::SteppedOffFace, ErrorKind::Failed),
            (TopologyFailure::SteppedOutsideUvDomain, ErrorKind::Failed),
            (TopologyFailure::TestVectorZero, ErrorKind::Failed),
            (TopologyFailure::TouchPointNotClassified, ErrorKind::Failed),
            (TopologyFailure::TrimBoundaryNotBuilt, ErrorKind::Failed),
            (TopologyFailure::UvTrimCurvesNotMade, ErrorKind::Failed),
            (TopologyFailure::ZeroSurfaceTangent, ErrorKind::Failed),
        ]);
    }

    #[test]
    fn topology_failures_keep_the_status_kind_and_entity_of_the_upstream_they_replace() {
        let vu = Some(EntityRef::Vertexuse(VertexuseId::from_index(3)));
        let cases = [
            (TopologyFailure::Failed("x"), SM_ERR),
            (TopologyFailure::Missing("x"), SM_ERR_NULL_POINTER),
            (TopologyFailure::InvalidValue("x"), SM_ERR_INVALID_INPUT),
            (TopologyFailure::Inconsistent("x"), SM_ERR_ASSERT_FAILURE),
            (TopologyFailure::OutOfMemory("x"), SM_ERR_OUT_OF_MEMORY),
            (
                TopologyFailure::DropFailed {
                    stop: DropStop::OutsideDomain,
                },
                SM_ERR_OUTSIDE_OF_DOMAIN,
            ),
        ];
        for (failure, code) in cases {
            for entity in [None, vu] {
                let typed = match entity {
                    Some(e) => SolidError::topology_at("topology::op", failure, e),
                    None => SolidError::topology("topology::op", failure),
                };
                let before = SolidError::Upstream {
                    operation: "topology::op",
                    code,
                    entity,
                };
                assert_eq!(typed.sm_status(), before.sm_status(), "{failure:?}");
                assert_eq!(typed.upstream_status(), Some(code), "{failure:?}");
                assert_eq!(super::super::upstream_status(&typed), Some(code));
                assert_eq!(typed.kind(), before.kind(), "{failure:?}");
                assert_eq!(typed.operation(), before.operation(), "{failure:?}");
                assert_eq!(typed.entity(), before.entity(), "{failure:?}");
                assert_eq!(typed.is_port_failure(), before.is_port_failure());
                assert_eq!(typed.is_status_answer(), before.is_status_answer());
                assert_eq!(
                    typed.is_unported_or_cancelled(),
                    before.is_unported_or_cancelled()
                );
                assert_eq!(typed.topology_failure(), Some(&failure));
            }
        }
        assert_eq!(
            SolidError::topology("topology::op", TopologyFailure::Missing("the edge's curve"))
                .to_string(),
            "topology::op: the edge's curve is missing"
        );
        assert_eq!(
            SolidError::topology_at(
                "topology::op",
                TopologyFailure::Failed("the vertex use has no point"),
                EntityRef::Vertexuse(VertexuseId::from_index(3)),
            )
            .to_string(),
            format!(
                "topology::op: the vertex use has no point ({})",
                EntityRef::Vertexuse(VertexuseId::from_index(3))
            )
        );
        assert_eq!(
            SolidError::topology("topology::op", TopologyFailure::Failed("x")).kind(),
            ErrorKind::Failed
        );
        assert_eq!(SolidError::sm_err("topology::op").topology_failure(), None);
    }

    /// A sample of the second set of converted files (`brep/p1`, `p5` to `p10`,
    /// `face/p2`): each keeps the operation, status, kind and entity of its `Upstream`.
    #[test]
    fn the_brep_edit_and_face_samples_keep_their_upstream_answers() {
        let samples = [
            (
                "topology::brep::p1",
                TopologyFailure::NoRegionGiven,
                SM_ERR_INVALID_INPUT,
            ),
            (
                "topology::brep::p5",
                TopologyFailure::Failed("editing is not enabled"),
                SM_ERR,
            ),
            (
                crate::topology::brep::p5::NO_VERTEX_SECTOR_OP,
                TopologyFailure::Missing("a vertex sector at the curve's start"),
                SM_ERR_NULL_POINTER,
            ),
            (
                "topology::brep::p6",
                TopologyFailure::Missing("the face's upward face use"),
                SM_ERR_NULL_POINTER,
            ),
            (
                "topology::brep::p7::unstitch",
                TopologyFailure::Failed("not every face could be copied"),
                SM_ERR,
            ),
            (
                "topology::brep::p8",
                TopologyFailure::InvalidValue("the curve loops are not valid"),
                SM_ERR_INVALID_INPUT,
            ),
            (
                "topology::brep::p9",
                TopologyFailure::Missing("the face use's mate"),
                SM_ERR_NULL_POINTER,
            ),
            (
                "topology::face::trim_curve_breaks",
                TopologyFailure::Failed("the trim curve has fewer than two knots"),
                SM_ERR,
            ),
        ];
        for (operation, failure, code) in samples {
            let typed = SolidError::topology(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), before.kind(), "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
        }
    }

    /// The named causes of the B-rep edits keep the status of the phrase each replaced, and
    /// have their class.
    #[test]
    fn the_brep_edit_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        let op = "topology::op";
        let cases = [
            (TopologyFailure::EditingDisabled, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::NoBrepGiven,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                TopologyFailure::NoRegionGiven,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                TopologyFailure::NoEdgeuseGiven,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (TopologyFailure::NotInBrep, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::VertexNotInRegion { at_end: true },
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::InfiniteRegionNotFirst,
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::VertexNotOnEdge, SM_ERR, K::InvalidInput),
            (TopologyFailure::ClosedEdge, SM_ERR, K::InvalidInput),
            (TopologyFailure::NotLamina, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::LaminaNeighbourBound,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::TooFewEdgeuses { given: 1 },
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::EdgeuseChainGap, SM_ERR, K::InvalidInput),
            (TopologyFailure::HitNotOnBoundary, SM_ERR, K::InvalidInput),
            (TopologyFailure::EdgeNotManifold, SM_ERR, K::Unsupported),
            (
                TopologyFailure::CurveNotBSpline { entity: None },
                SM_ERR_NULL_POINTER,
                K::Unsupported,
            ),
            (
                TopologyFailure::SurfaceWithoutNurbs { entity: None },
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (TopologyFailure::FaceWithoutEdges, SM_ERR, K::Unsupported),
            (TopologyFailure::VoidOwnerUndecided, SM_ERR, K::Unsupported),
            (TopologyFailure::WireEndSqueezed, SM_ERR, K::Unsupported),
            (
                TopologyFailure::TrimCurveOffEnd {
                    at_end: true,
                    to_vertex: false,
                    distance: 1.0,
                    tolerance: 0.5,
                },
                SM_ERR,
                K::NotWithinTolerance,
            ),
            (
                TopologyFailure::SideUndecided {
                    why: SideOpen::NotProjectedOnce,
                },
                SM_ERR,
                K::Failed,
            ),
            (TopologyFailure::NoFootOnSurface, SM_ERR, K::Failed),
            (TopologyFailure::TestVectorZero, SM_ERR, K::Failed),
            (
                TopologyFailure::SurfaceCacheNotMade,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (TopologyFailure::NoRadialSector, SM_ERR, K::Failed),
            (
                TopologyFailure::HitAtRayStart {
                    distance: 0.0,
                    tolerance: 1e-12,
                },
                SM_ERR,
                K::Failed,
            ),
            (TopologyFailure::CoincidenceUndecided, SM_ERR, K::Failed),
            (TopologyFailure::NoMatingCurve, SM_ERR, K::Failed),
            (
                TopologyFailure::CurveNotApproximated,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                TopologyFailure::EdgeuseWithoutEdge,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                TopologyFailure::GatheredBothSides,
                SM_ERR_ASSERT_FAILURE,
                K::Failed,
            ),
            (
                TopologyFailure::RadialFaceWithoutSurface,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::RadialRimWithoutEdge,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::RadialSweepNeedsCones,
                SM_ERR,
                K::Unsupported,
            ),
            (TopologyFailure::RadialRimsNotEllipses, SM_ERR, K::Failed),
            (TopologyFailure::RadialRimsNotAnnulus, SM_ERR, K::Failed),
            (TopologyFailure::RadialCapWithoutPlane, SM_ERR, K::Failed),
            (TopologyFailure::RadialRimsOffEndPlane, SM_ERR, K::Failed),
            (TopologyFailure::RadialSweepNotOutward, SM_ERR, K::Failed),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        assert_eq!(
            SolidError::topology(op, TopologyFailure::RadialFaceWithoutSurface).to_string(),
            "topology::op: the drafted face has no surface"
        );
        assert_eq!(
            SolidError::topology(op, TopologyFailure::RadialRimWithoutEdge).to_string(),
            "topology::op: a rim edge use has no edge"
        );
        // the approximation's failure stays its cause, and decides defect or refusal
        let why = "a step the kernel got wrong";
        let cause = SolidError::topology(op, TopologyFailure::Defect { why });
        let e = Failure::new(op, TopologyFailure::CurveNotApproximated)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    /// The named causes of the B-rep edits of `brep/p4` keep the status of the phrase each
    /// replaced, and have their class.
    #[test]
    fn the_brep_p4_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        let cases = [
            (TopologyFailure::EdgeNotDeletable, SM_ERR, K::Unsupported),
            (
                TopologyFailure::InnerLoopsOnBothSides,
                SM_ERR,
                K::Unsupported,
            ),
            (TopologyFailure::LaminaEdgeIsStrut, SM_ERR, K::Unsupported),
            (TopologyFailure::VertexHasEdges, SM_ERR, K::InvalidInput),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology("topology::op", failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
    }

    /// The named causes of the Boolean's proto topology keep the status of the phrase each
    /// replaced, and have their class.
    #[test]
    fn the_proto_topology_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        use TopologyFailure as T;
        let op = "topology::op";
        let cases = [
            (T::NoFootOnSeam, SM_ERR, K::Failed),
            (T::ClassificationParametersUnset, SM_ERR, K::InvalidInput),
            (
                T::EdgesOnDifferentBreps,
                SM_ERR_ASSERT_FAILURE,
                K::InvalidInput,
            ),
            (T::AbsorbedCurveAtNoFiniteDistance, SM_ERR, K::Failed),
            (T::BrepSideNotOneOrTwo { which: 3 }, SM_ERR, K::InvalidInput),
            (T::ProtoVertexNotAnEnd, SM_ERR, K::InvalidInput),
            (
                T::ProtoEdgeWithoutDefinitions,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                T::DefinitionWithoutSourceTopology,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (T::MergeGaveNoVertex { new_vertices: 0 }, SM_ERR, K::Failed),
            (T::NoFinalVertexAtEnd, SM_ERR_NULL_POINTER, K::Failed),
            (
                T::ClassificationOffTopology,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                T::OldEdgeNotAmongSplit,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (T::SplitDefinitionNotAdded, SM_ERR_NULL_POINTER, K::Failed),
            (T::CurveStoreFull, SM_ERR_NULL_POINTER, K::Unsupported),
            (T::OverlapBelowSplitResolution, SM_ERR, K::Failed),
            (T::IntersectingProtoEdgeEmpty, SM_ERR, K::Failed),
            (T::NotAMatedPair, SM_ERR, K::Failed),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        // the split's vertex definition keeps the failure that kept it out as its cause,
        // which decides defect or not
        let why = "a step the kernel got wrong";
        let cause = SolidError::topology(op, T::Defect { why });
        let e = Failure::new(op, T::SplitDefinitionNotAdded)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        let cause = SolidError::topology(op, T::ClassificationOffTopology);
        let e = Failure::new(op, T::SplitDefinitionNotAdded)
            .caused_by(cause.clone())
            .into_error();
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.kind(), K::Failed);
    }

    /// The named causes of the B-rep constructor, the file and projection wrappers and the
    /// owner lists keep the status of the phrase each replaced, and have their class.
    #[test]
    fn the_construction_causes_keep_their_status_and_have_their_class() {
        use ConstructorPart as P;
        use ErrorKind as K;
        use TopologyFailure as T;
        let op = "topology::op";
        let slots = T::TooManyOutputSlots {
            asked: 9,
            fits_below: 3,
        };
        let not_open = T::ConstructorNotOpen {
            call: "EndShell",
            part: P::Shell,
        };
        let still_open = T::ConstructorStillOpen {
            call: "EndShell",
            part: P::Face,
        };
        let cases = [
            (T::NoDataGiven, SM_ERR_INVALID_INPUT, K::InvalidInput),
            (T::NoCurveGiven, SM_ERR_INVALID_INPUT, K::InvalidInput),
            (T::NoSurfaceGiven, SM_ERR_NULL_POINTER, K::InvalidInput),
            (T::PartNotEmpty, SM_ERR_INVALID_INPUT, K::InvalidInput),
            (slots, SM_ERR_OUT_OF_MEMORY, K::InvalidInput),
            (T::AllocationFailed, SM_ERR_OUT_OF_MEMORY, K::Failed),
            (T::NoProjectedCurves, SM_ERR, K::Failed),
            (T::NoPlaneProjection, SM_ERR, K::Unsupported),
            (not_open, SM_ERR, K::InvalidInput),
            (still_open, SM_ERR, K::InvalidInput),
            (T::EdgeCurveAlreadySet, SM_ERR, K::InvalidInput),
            (T::NoFootOnCurve, SM_ERR, K::Failed),
            (T::LoopMatesDisagree, SM_ERR, K::InvalidInput),
            (T::OwnerListBroken, SM_ERR, K::InvalidInput),
            (
                T::OwnerListOverCount { list_size: 2 },
                SM_ERR,
                K::InvalidInput,
            ),
            (T::NothingToLink, SM_ERR, K::InvalidInput),
            (T::NotOnOwnerList, SM_ERR, K::InvalidInput),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        assert_eq!(
            SolidError::topology(op, not_open).to_string(),
            "topology::op: the B-rep constructor's EndShell: no shell is open"
        );
        assert_eq!(
            SolidError::topology(op, still_open).to_string(),
            "topology::op: the B-rep constructor's EndShell: a face is still open"
        );
        let curve = T::ConstructorNotOpen {
            call: "SetLimits",
            part: P::EdgeCurve,
        };
        assert_eq!(
            SolidError::topology(op, curve).to_string(),
            "topology::op: the B-rep constructor's SetLimits: the edge has no curve yet"
        );
    }

    /// The named causes of the B-rep edits of `brep/p5` keep the status of the phrase each
    /// replaced, and have their class.
    #[test]
    fn the_brep_p5_causes_keep_their_status_and_have_their_class() {
        use crate::topology::{EdgeId, FaceId};
        use ErrorKind as K;
        let op = "topology::op";
        let edge = Some(EntityRef::Edge(EdgeId::from_index(2)));
        let face = Some(EntityRef::Face(FaceId::from_index(1)));
        let cases = [
            (
                TopologyFailure::NoVertexGiven,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::NoFaceGiven,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (TopologyFailure::NoInfiniteRegion, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::VertexLoopInSharedFace,
                SM_ERR,
                K::Unsupported,
            ),
            (
                TopologyFailure::VertexNotOnTwoEdges { edges: 3 },
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::EdgeNotOnVertex, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::EdgeCurveNotJoinable { entity: edge },
                SM_ERR,
                K::Unsupported,
            ),
            (TopologyFailure::CurvesNotJoined, SM_ERR, K::Failed),
            (TopologyFailure::CurvesNotOneCurve, SM_ERR, K::Unsupported),
            (
                TopologyFailure::EdgeWithoutCurve,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::InfiniteRegionNotFound,
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                TopologyFailure::VerticesShareNoRegion,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::NoVertexSector { at_end: true },
                SM_ERR_NULL_POINTER,
                K::Failed,
            ),
            (
                TopologyFailure::NoRegionsToKeepGiven,
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::NoFiniteRegion, SM_ERR, K::InvalidInput),
            (TopologyFailure::FaceStitchFailed, SM_ERR, K::Failed),
            (
                TopologyFailure::SurfaceNotTransformable { entity: face },
                SM_ERR,
                K::Unsupported,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        // the entity a cause carries is in its message, not the failure's entity
        let e = SolidError::topology(op, TopologyFailure::EdgeCurveNotJoinable { entity: edge });
        assert_eq!(e.entity(), None);
        assert!(e
            .to_string()
            .contains(&EntityRef::Edge(EdgeId::from_index(2)).to_string()));
        // the ignored step's failure stays the cause, and decides defect or refusal
        let why = "a step the kernel got wrong";
        let step = SolidError::topology(op, TopologyFailure::Defect { why });
        let e = Failure::new(op, TopologyFailure::FaceStitchFailed)
            .caused_by(step.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&step));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR));
    }

    /// The named causes of the B-rep cache and the file reads and writes keep the status of
    /// the phrase each replaced, and have their class.
    #[test]
    fn the_cache_and_file_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        use TopologyFailure as T;
        let op = "topology::op";
        let cases = [
            (
                T::SurfaceWithoutGenerator,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (T::EdgeWithoutEdgeuses, SM_ERR_NULL_POINTER, K::InvalidInput),
            (
                T::CurveOwnerUnresolved,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                T::SurfaceWithoutOwningFace,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                T::SolveViewWithoutCache,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (T::CacheTargetNotBrep, SM_ERR, K::InvalidInput),
            (T::NoInputStream, SM_ERR_NULL_POINTER, K::InvalidInput),
            (
                T::RecordTypeUnknown { type_code: 7 },
                SM_ERR,
                K::InvalidInput,
            ),
            (T::AttributeSlotEmpty, SM_ERR_NULL_POINTER, K::InvalidInput),
            (T::BlendRecordNotProved, SM_ERR, K::Failed),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        // the blend proof's failure stays the cause, and decides defect or refusal
        let why = "a step the kernel got wrong";
        let cause = SolidError::topology(op, T::Defect { why });
        let e = Failure::new(op, T::BlendRecordNotProved)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        // a net the proof refuses as input (`recertify`'s `InvalidInput`) reads as no defect
        let cause = SolidError::invalid_input(op, "the net is not within its bound");
        let e = Failure::new(op, T::BlendRecordNotProved)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.kind(), K::Failed);
        assert_eq!(e.upstream_status(), Some(SM_ERR));
    }

    

    /// A reviewed defect is of class 127 with the status of the phrase cause it replaces,
    /// and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why = "the edge use the loop walk just reached has no loop use, which the B-rep's links always give";
        let defect = TopologyFailure::Defect { why };
        let op = "topology::op";
        super::super::tests::assert_defect(
            &SolidError::topology(op, defect),
            &SolidError::topology(op, TopologyFailure::Failed("x")),
            op,
            SM_ERR,
            &format!("{op}: stage_failed: {why}"),
        );
        let missing = Failure::new(op, defect)
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        super::super::tests::assert_defect(
            &missing,
            &SolidError::topology(op, TopologyFailure::Missing("x")),
            op,
            SM_ERR_NULL_POINTER,
            &format!("{op}: stage_failed: {why}"),
        );
        assert_eq!(missing.topology_failure(), Some(&defect));
    }

    /// The named causes of the topology entity routines (edges, edge uses, faces, loop uses,
    /// shells, vertex uses, the traverser) keep the status of the phrase cause each replaced,
    /// answer with it the way an `Upstream` does, and have the kind their doc says.
    #[test]
    fn the_topology_entity_causes_keep_their_statuses() {
        let op = "topology::op";
        let cases = [
            (
                TopologyFailure::FaceWithoutSurface,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::EdgeWithoutCurve,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::NoStartEdgeUse,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::NotAnEdgeVertexUse,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::EdgeUseNotInLoop,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::NewPrimaryNotOnEdge,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::NotFourEdgeUses { found: 5 },
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::ZeroLengthVector,
                SM_ERR_INVALID_INPUT,
                ErrorKind::InvalidInput,
            ),
            (TopologyFailure::NoFaceUses, SM_ERR, ErrorKind::InvalidInput),
            (
                TopologyFailure::NoCurvesAskedFor,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::LoopIsOuter,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::LoopNotOnFace,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::LoopEdgeNotLamina,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::FaceUseNotInShell,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::RecipientIsVertexShell,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::SourceIsVertexShell,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::EdgeUseNotOnLoopUse,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::EdgesNotChained { index: 5 },
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::DegenerateEdgeInterval,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::DegenerateUvDomain,
                SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::LoopTooLong { limit: 5 },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::NoRadialCandidate,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::NoRadialSectorBetween,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::EdgeUseNotClassified,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::ShellSideUndecided {
                    forward: 5,
                    backward: 5,
                },
                SM_ERR,
                ErrorKind::Failed,
            ),
            (TopologyFailure::NoInteriorPoint, SM_ERR, ErrorKind::Failed),
            (
                TopologyFailure::NoIsoLineCrossesFace,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (TopologyFailure::IsoLineNotMade, SM_ERR, ErrorKind::Failed),
            (
                TopologyFailure::NoSampleOnSurface,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (TopologyFailure::SteppedOffFace, SM_ERR, ErrorKind::Failed),
            (
                TopologyFailure::SteppedOutsideUvDomain,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::NoStepInsideInterval,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::BinormalStaysZero,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::ZeroSurfaceTangent,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::TrimBoundaryNotBuilt,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (
                TopologyFailure::TouchPointNotClassified,
                SM_ERR,
                ErrorKind::Failed,
            ),
            (TopologyFailure::SeamSplitFailed, SM_ERR, ErrorKind::Failed),
            (
                TopologyFailure::VertexUseNotOnFace,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::EdgeUseNotOnFace,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::FaceUseWithoutShell,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::ShellHasNoFaceUses,
                SM_ERR_NULL_POINTER,
                ErrorKind::InvalidInput,
            ),
            (
                TopologyFailure::UvTrimCurveNotMade,
                SM_ERR_NULL_POINTER,
                ErrorKind::Failed,
            ),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(
                super::super::upstream_status(&e),
                Some(status),
                "{failure:?}"
            );
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.operation(), op, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
            assert!(e.is_status_answer(), "{failure:?}");
            assert!(e.to_string().starts_with("topology::op: "), "{failure:?}");
        }
        // A site whose phrase cause had another status than the named cause's keeps it.
        let at_site = Failure::new(op, TopologyFailure::FaceWithoutSurface)
            .with_status(SM_ERR)
            .into_error();
        assert_eq!(at_site.sm_status(), Some(SM_ERR));
        assert_eq!(super::super::upstream_status(&at_site), Some(SM_ERR));
        assert_eq!(at_site.kind(), ErrorKind::InvalidInput);
        // A reviewed consistency defect keeps the assertion status of the check it replaced.
        let asserted = Failure::new(op, TopologyFailure::Defect { why: "x" })
            .with_status(SM_ERR_ASSERT_FAILURE)
            .into_error();
        assert_eq!(asserted.sm_status(), Some(SM_ERR_ASSERT_FAILURE));
        assert_eq!(asserted.kind(), ErrorKind::StageFailed);
        assert!(asserted.is_defect());
    }

    /// The named causes of the later B-rep edits (face copy and surface transfer) keep the
    /// status of the phrase each replaced, and have their class.
    #[test]
    fn the_face_copy_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        let op = "topology::op";
        let cases = [
            (
                TopologyFailure::NoTrimmedBSpline,
                SM_ERR_INVALID_INPUT,
                K::Failed,
            ),
            (TopologyFailure::FaceListedTwice, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::EdgesNotSharingVertices,
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::NoSectorForNewEdgeuse, SM_ERR, K::Failed),
            (TopologyFailure::NoClassifiablePoint, SM_ERR, K::Failed),
            (TopologyFailure::UvTrimCurvesNotMade, SM_ERR, K::Failed),
            (TopologyFailure::FacesNotCopiedOnce, SM_ERR, K::Failed),
            (
                TopologyFailure::NoRegionGiven,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                TopologyFailure::UnorientedLoopsOnNonG1Surface,
                SM_ERR,
                K::Unsupported,
            ),
            (TopologyFailure::FaceWithoutLoops, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::LoopsNotClosedOrPlanar {
                    closed: false,
                    on_plane: true,
                },
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::CurveEndWithoutTangent,
                SM_ERR,
                K::Unsupported,
            ),
            (TopologyFailure::LoopWithoutNormal, SM_ERR, K::InvalidInput),
            (TopologyFailure::LoopOrientationUndecided, SM_ERR, K::Failed),
            (TopologyFailure::LoopsMisoriented, SM_ERR, K::InvalidInput),
            (TopologyFailure::LoopJumpsInUv, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::SurfaceDiscontinuous,
                SM_ERR,
                K::Unsupported,
            ),
            (
                TopologyFailure::LoopIndexOutOfRange { index: 2, loops: 2 },
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                TopologyFailure::CurveIndexOutOfRange { index: 7 },
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::CurveNotInLoops, SM_ERR, K::InvalidInput),
            (TopologyFailure::NoLoops, SM_ERR, K::InvalidInput),
            (TopologyFailure::CurvesNotInOneLoop, SM_ERR, K::InvalidInput),
            (TopologyFailure::CurvesNotAdjacent, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::CurveSlotEmpty,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::UvDomainOutsideSurface,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::CurveLoopsInvalid,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (TopologyFailure::NotASheet, SM_ERR, K::InvalidInput),
            (TopologyFailure::VertexusesNotGiven, SM_ERR, K::InvalidInput),
            (
                TopologyFailure::VertexusesOnDifferentFaces,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::UnknownShellType { shell_type: 9 },
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::VertexWithoutUses,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::FaceWithoutUses,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::LoopRecordWithoutEdgeuse,
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::NoEdgeToAimAt, SM_ERR, K::Unsupported),
            (TopologyFailure::RayFoundNoRegion, SM_ERR, K::Failed),
            // the class is the cause's
            (
                TopologyFailure::NoPlaneThroughCurves {
                    class: K::Unsupported,
                },
                SM_ERR,
                K::Unsupported,
            ),
            (
                TopologyFailure::FaceNotMade {
                    class: K::InvalidInput,
                },
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::LoopSplitNoFace, SM_ERR, K::Failed),
            (TopologyFailure::LoopSplitFaceEarly, SM_ERR, K::Failed),
            (TopologyFailure::EdgeNotSplit, SM_ERR, K::Failed),
            (TopologyFailure::SheetReoriented, 1, K::Failed),
            (
                TopologyFailure::TooFewSurfaces {
                    faces: 3,
                    surfaces: 2,
                },
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
            ),
            (
                TopologyFailure::VerticesNotJoinable,
                SM_ERR_INVALID_INPUT,
                K::InvalidInput,
            ),
            (
                TopologyFailure::VertexuseWithoutVertex,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::CurveNotOwnedByEdge,
                SM_ERR,
                K::InvalidInput,
            ),
            (
                TopologyFailure::EdgeEndOffVertex {
                    distance: 0.1,
                    tolerance: 0.01,
                },
                SM_ERR,
                K::NotWithinTolerance,
            ),
            // the class is the cause's
            (
                TopologyFailure::MatrixNotDecomposed {
                    class: K::InvalidInput,
                },
                SM_ERR,
                K::InvalidInput,
            ),
            (TopologyFailure::MergedGroupNotOneFace, SM_ERR, K::Failed),
            (TopologyFailure::SectionPlaneNotMade, SM_ERR, K::Failed),
        ];
        for (failure, status, kind) in cases {
            let e = SolidError::topology(op, failure);
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.topology_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
        }
        // the trim curves' failure stays their cause, and decides defect or refusal
        let why = "a step the kernel got wrong";
        let cause = SolidError::topology(op, TopologyFailure::Defect { why });
        let e = Failure::new(op, TopologyFailure::UvTrimCurvesNotMade)
            .caused_by(cause.clone())
            .into_error();
        assert_eq!(e.cause(), Some(&cause));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR));
    }

    

    

    /// A stop gives back the status it was made from, and `DropFailed` keeps the status and
    /// the kind it had when it carried that status (`kind_of_status`); only a drop that
    /// succeeded makes no stop (RFC 0024 §8.4). The statuses are every number a goldens
    /// runner writes into a drop record (0 to 1100), the named stops, both sides of them and
    /// the extremes.
    #[test]
    fn a_drop_stop_keeps_the_status_and_the_kind_of_the_failure_it_replaces() {
        for status in (-2..=1200).chain([i32::MIN, i32::MAX]) {
            let Some(stop) = DropStop::from_status(status) else {
                assert_eq!(status, SM_SUCCESS);
                continue;
            };
            assert_eq!(stop.status(), status, "{stop:?}");
            let failure = TopologyFailure::DropFailed { stop };
            assert_eq!(failure.comparison_status(), status, "{stop:?}");
            assert_eq!(
                failure.kind(),
                crate::error::kind_of_status(status),
                "{stop:?}"
            );
        }
        for (status, stop) in [
            (SM_ERR_DEGENERATE_SURFACE, DropStop::DegenerateSurface),
            (SM_ERR_OUTSIDE_OF_DOMAIN, DropStop::OutsideDomain),
            (SM_ERR_BAD_FIND_DEGEN_PARAM, DropStop::NoDegenerateParameter),
            (SM_ERR_NOT_WITHIN_TOLERANCE, DropStop::NotWithinTolerance),
            (SM_ERR_UNKNOWN, DropStop::Unrecorded),
            (SM_ERR, DropStop::Step(SM_ERR)),
        ] {
            assert_eq!(DropStop::from_status(status), Some(stop));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
