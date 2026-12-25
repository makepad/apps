
    use super::*;
    use crate::SolidError;

    /// The causes that took their class from their status have it whatever status they are
    /// recorded with (#21871).
    #[test]
    fn primitive_causes_have_their_class_whatever_their_status() {
        crate::error::tests::assert_kind_of_cause(&[
            (PrimitiveFailure::AxisInsideFace, ErrorKind::Failed),
            (PrimitiveFailure::CircleNotMade, ErrorKind::Failed),
            (PrimitiveFailure::ConeSurfaceNotMade, ErrorKind::Failed),
            (PrimitiveFailure::CylinderDomainNotSet, ErrorKind::Failed),
            (PrimitiveFailure::Failed("x"), ErrorKind::Failed),
            (PrimitiveFailure::HelixNotEvaluated, ErrorKind::Failed),
            (PrimitiveFailure::Missing("x"), ErrorKind::Missing),
            (PrimitiveFailure::PlaneCannotCover, ErrorKind::InvalidInput),
            (PrimitiveFailure::PolygonSideNotMade, ErrorKind::Failed),
            (PrimitiveFailure::SheetHasNoFace, ErrorKind::Failed),
            (PrimitiveFailure::SweptFaceNotMade, ErrorKind::Failed),
            (PrimitiveFailure::SweptSurfaceNotMade, ErrorKind::Failed),
        ]);
    }

    #[test]
    fn primitive_failures_keep_the_status_and_kind_of_the_upstream_they_replace() {
        let cases = [
            (PrimitiveFailure::Failed("x"), SM_ERR),
            (PrimitiveFailure::Missing("x"), SM_ERR_NULL_POINTER),
            (
                PrimitiveFailure::HelixDeviates {
                    deviation: 2.0,
                    tolerance: 1.0,
                },
                SM_ERR_NOT_WITHIN_TOLERANCE,
            ),
            (PrimitiveFailure::AxisInsideFace, SM_ERR_AXIS_INSIDE_FACE),
            (PrimitiveFailure::PlaneCannotCover, SM_ERR_INVALID_INPUT),
        ];
        for (failure, code) in cases {
            let typed = SolidError::primitive("primitive::op", failure);
            let before = SolidError::Upstream {
                operation: "primitive::op",
                code,
                entity: None,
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
            assert_eq!(typed.primitive_failure(), Some(&failure));
        }
        assert_eq!(
            SolidError::primitive(
                "primitive::op",
                PrimitiveFailure::Missing("the face's surface")
            )
            .to_string(),
            "primitive::op: the face's surface is missing"
        );
        assert_eq!(
            SolidError::primitive(
                "primitive::op",
                PrimitiveFailure::Failed("the step could not go on")
            )
            .to_string(),
            "primitive::op: the step could not go on"
        );
        assert_eq!(
            SolidError::primitive(
                "primitive::op",
                PrimitiveFailure::HelixDeviates {
                    deviation: 0.5,
                    tolerance: 0.25,
                }
            )
            .kind(),
            ErrorKind::NotWithinTolerance
        );
        assert_eq!(
            SolidError::primitive("primitive::op", PrimitiveFailure::Failed("x"))
                .primitive_failure(),
            Some(&PrimitiveFailure::Failed("x"))
        );
        assert_eq!(
            SolidError::sm_err("primitive::op").primitive_failure(),
            None
        );
    }

    

    /// A reviewed defect is of class 127 with the status of the phrase cause it replaces,
    /// and says why.
    #[test]
    fn a_reviewed_defect_is_class_127_with_its_reason() {
        let why = "the face the extrusion just built has no loop, which its own construction always gives";
        let defect = PrimitiveFailure::Defect { why };
        let op = "primitive::op";
        super::super::tests::assert_defect(
            &SolidError::primitive(op, defect),
            &SolidError::primitive(op, PrimitiveFailure::Failed("x")),
            op,
            SM_ERR,
            &format!("{op}: stage_failed: {why}"),
        );
        let missing = Failure::new(op, defect)
            .with_status(SM_ERR_NULL_POINTER)
            .into_error();
        super::super::tests::assert_defect(
            &missing,
            &SolidError::primitive(op, PrimitiveFailure::Missing("x")),
            op,
            SM_ERR_NULL_POINTER,
            &format!("{op}: stage_failed: {why}"),
        );
        assert_eq!(missing.primitive_failure(), Some(&defect));
    }

    /// The named causes of the profile-driven primitives keep the status of the phrase each
    /// replaced, and have their class; a caught error stays the cause.
    #[test]
    fn the_profile_primitive_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        let op = "primitive::op";
        let cases = [
            (
                PrimitiveFailure::EdgeWithoutCurve,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "the edge has no curve",
            ),
            (
                PrimitiveFailure::NoCurveGiven,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "no curve was given",
            ),
            (
                PrimitiveFailure::HeightTooSmall {
                    height: 0.0,
                    minimum: 1e-12,
                },
                SM_ERR,
                K::InvalidInput,
                "the height 0 is below the zero tolerance 0.000000000001",
            ),
            (
                PrimitiveFailure::NoRegion,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "there is no region to build the faces in",
            ),
            (
                PrimitiveFailure::TreeLeavesMoreBreps { left: 2, given: 1 },
                SM_ERR,
                K::InvalidInput,
                "the Boolean tree leaves 2 B-reps, more than the 1 it was given",
            ),
            (
                PrimitiveFailure::TreeLeftNoBrep,
                SM_ERR_NULL_POINTER,
                K::Failed,
                "a slot the Boolean tree leaves holds no B-rep",
            ),
            (
                PrimitiveFailure::PathTurnsBack,
                SM_ERR,
                K::Unsupported,
                "the path turns back on itself at a corner",
            ),
            (
                PrimitiveFailure::SweepDoesNotClose,
                SM_ERR,
                K::Unsupported,
                "the sweep does not close",
            ),
            (
                PrimitiveFailure::SweepEnclosesNoMaterial,
                SM_ERR,
                K::Failed,
                "the sweep encloses no material",
            ),
            (
                PrimitiveFailure::SweepAngleTooSmall {
                    angle: 0.0,
                    minimum: 0.5,
                },
                SM_ERR,
                K::InvalidInput,
                "the sweep angle 0 is below the zero tolerance 0.5",
            ),
            (
                PrimitiveFailure::ConeSideTooShort {
                    length: 0.25,
                    minimum: 0.5,
                },
                SM_ERR,
                K::InvalidInput,
                "a cone side of length 0.25 is not longer than the tolerance 0.5",
            ),
            (
                PrimitiveFailure::ConeHasNoRadius {
                    base: 0.0,
                    top: 0.25,
                    minimum: 0.5,
                },
                SM_ERR,
                K::InvalidInput,
                "the cone's radii 0 and 0.25 are both within the tolerance 0.5",
            ),
            (
                PrimitiveFailure::ProfileFrameDegenerate,
                SM_ERR,
                K::InvalidInput,
                "the profile's frame is degenerate",
            ),
            (
                PrimitiveFailure::TooFewProfiles { profiles: 1 },
                SM_ERR,
                K::InvalidInput,
                "a skin needs at least two profiles, not 1",
            ),
            (
                PrimitiveFailure::ProfilesDoNotMatch { profile: 2 },
                SM_ERR,
                K::InvalidInput,
                "profile 2 does not match the first",
            ),
            (
                PrimitiveFailure::ProfileMakesSeveralFaces { faces: 2 },
                SM_ERR,
                K::InvalidInput,
                "a profile makes 2 faces, not one",
            ),
            (
                PrimitiveFailure::ProfileNotOneComposite { composites: 0 },
                SM_ERR,
                K::InvalidInput,
                "the profile's curves make 0 composite curves, not one",
            ),
            (
                PrimitiveFailure::OffsetMakesNoCurves,
                SM_ERR,
                K::Failed,
                "the untrimmed offset makes no curves",
            ),
            (
                PrimitiveFailure::SeamWeightNotPositive { weight: -0.5 },
                SM_ERR,
                K::Failed,
                "a seam pcurve weight -0.5 is not positive",
            ),
            (
                PrimitiveFailure::SeamLeavesSpan { tau: 1.5 },
                SM_ERR,
                K::Failed,
                "a seam piece leaves its span, at 1.5 across it",
            ),
        ];
        for (failure, status, kind, message) in cases {
            let e = SolidError::primitive(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.primitive_failure(), Some(&failure));
            assert!(!e.is_defect() && !e.is_refusal(), "{failure:?}");
            assert_eq!(e.to_string(), format!("{op}: {message}"));
        }
        // a caught error stays the cause; the status and class stay the site's
        let caught = SolidError::invalid_input(op, "an axis has zero length");
        let e = Failure::new(op, PrimitiveFailure::ProfileFrameDegenerate)
            .caused_by(caught)
            .into_error();
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), K::InvalidInput);
    }

    /// The named causes keep the status of the phrase each replaced, and have their class;
    /// a caught error stays the cause, and decides defect or refusal.
    #[test]
    fn the_named_primitive_causes_keep_their_status_and_have_their_class() {
        use ErrorKind as K;
        let op = "primitive::op";
        let cases = [
            (
                PrimitiveFailure::CurvesMakeNoLoop,
                SM_ERR,
                K::InvalidInput,
                "the curves make no loop",
            ),
            (
                PrimitiveFailure::OffsetMakesNoSurface,
                SM_ERR,
                K::Degenerate,
                "the offset collapses the surface, so it makes no surface",
            ),
            (
                PrimitiveFailure::HelixNotEvaluated,
                SM_ERR,
                K::Failed,
                "the fitted helix could not be evaluated",
            ),
            (
                PrimitiveFailure::PolygonSideNotMade,
                SM_ERR,
                K::Failed,
                "a polygon side could not be made",
            ),
            (
                PrimitiveFailure::MergeOperandMissing { other: false },
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "the merge stage has no primary operand",
            ),
            (
                PrimitiveFailure::MergeOperandMissing { other: true },
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "the merge stage has no other operand",
            ),
            (
                PrimitiveFailure::MergeGaveNoBrep,
                SM_ERR_NULL_POINTER,
                K::StageFailed,
                "the merge gave no result B-rep",
            ),
            (
                PrimitiveFailure::PlanarDifferenceEmpty,
                SM_ERR_NULL_POINTER,
                K::Degenerate,
                "the planar difference had an operand with no faces, so it made no B-rep",
            ),
            (
                PrimitiveFailure::FaceWithoutSurface,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "the face has no surface",
            ),
            (
                PrimitiveFailure::EdgeWithoutFace,
                SM_ERR_NULL_POINTER,
                K::InvalidInput,
                "the edge bounds no face",
            ),
            (
                PrimitiveFailure::SheetHasNoFace,
                SM_ERR,
                K::Failed,
                "the sheet's face could not be made",
            ),
            (
                PrimitiveFailure::CircleNotMade,
                SM_ERR,
                K::Failed,
                "the circle could not be built",
            ),
            (
                PrimitiveFailure::CylinderDomainNotSet,
                SM_ERR,
                K::Failed,
                "the cylinder could not be bounded to the height",
            ),
            (
                PrimitiveFailure::ConeSurfaceNotMade,
                SM_ERR,
                K::Failed,
                "the cone surface could not be built",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::ArcNotHalfOrFull {
                    angle: 90.0,
                }),
                SM_ERR,
                K::InvalidInput,
                "the arc of 90 degrees is neither a half nor a full circle",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(
                    AnalyticSweepRefusal::HalfCircleEndOffAxis {
                        distance: 0.5,
                        tolerance: 0.25,
                    },
                ),
                SM_ERR,
                K::InvalidInput,
                "an end of the half circle is 0.5 off the axis, more than the tolerance 0.25",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::LineOnAxis),
                SM_ERR,
                K::InvalidInput,
                "the line lies on the axis",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::LineSkewToAxis),
                SM_ERR,
                K::InvalidInput,
                "the line is skew to the axis: it sweeps a hyperboloid, not a cone",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::CrossesAxis),
                SM_ERR,
                K::InvalidInput,
                "the curve crosses the axis inside its ends",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::RunsAlongAxis),
                SM_ERR,
                K::InvalidInput,
                "the curve runs along the axis",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::FullCircleMeetsAxis),
                SM_ERR,
                K::InvalidInput,
                "the full circle meets the axis",
            ),
            (
                PrimitiveFailure::AnalyticSweepRefused(AnalyticSweepRefusal::NotLineOrArc),
                SM_ERR,
                K::InvalidInput,
                "the curve is neither a line nor an arc",
            ),
            (
                PrimitiveFailure::SphereEdgeNotDropped { tolerance: 0.5 },
                SM_ERR_NULL_POINTER,
                K::Failed,
                "the drop of a sphere patch's edge onto the cap patch found no UV curve at the tolerance 0.5",
            ),
            (
                PrimitiveFailure::SweptSurfaceNotMade,
                SM_ERR,
                K::Failed,
                "no analytic surface could be built",
            ),
            (
                PrimitiveFailure::NoProfiles,
                SM_ERR,
                K::InvalidInput,
                "no profiles to sweep",
            ),
            (
                PrimitiveFailure::SectionNotFinite,
                SM_ERR,
                K::InvalidInput,
                "a section gives a non-finite value",
            ),
            (
                PrimitiveFailure::SectionLoopNoInterval,
                SM_ERR,
                K::InvalidInput,
                "a section loop has no finite parameter interval",
            ),
            (
                PrimitiveFailure::SectionLayersDiffer { first: 1, this: 2 },
                SM_ERR,
                K::InvalidInput,
                "the sections have different numbers of loops: 1 in the first, 2 in this one",
            ),
            (
                PrimitiveFailure::ClosestPointNotFound,
                SM_ERR_NULL_POINTER,
                K::Failed,
                "the closest point on the scale reference was not found",
            ),
            (
                PrimitiveFailure::OffsetMapMissing,
                SM_ERR,
                K::InvalidInput,
                "the offset curve has no offset map",
            ),
            (
                PrimitiveFailure::OffsetMapIndexOutOfRange { index: 3, len: 2 },
                SM_ERR,
                K::InvalidInput,
                "the offset map's index 3 is outside its 2 curves",
            ),
            (
                PrimitiveFailure::OffsetFacesMissing,
                SM_ERR,
                K::Failed,
                "the offset curve's faces are missing",
            ),
            (
                PrimitiveFailure::RuledSidesTooShort {
                    lengths: [0.5, 0.25],
                    minimum: 1.0,
                },
                SM_ERR,
                K::Degenerate,
                "both ruled sides, of lengths 0.5 and 0.25, are shorter than 1",
            ),
            (
                PrimitiveFailure::ProfileSlotEmpty,
                SM_ERR,
                K::InvalidInput,
                "a profile curve slot is empty",
            ),
            (
                PrimitiveFailure::ProfileMakesNoWire,
                SM_ERR,
                K::Failed,
                "a profile curve makes no wire",
            ),
            (
                PrimitiveFailure::CappedSweepNoRepetition,
                SM_ERR,
                K::InvalidInput,
                "a capped repeated sweep needs at least one repetition",
            ),
            (
                PrimitiveFailure::CappedRevolutionRepeats { repetitions: 2 },
                SM_ERR,
                K::InvalidInput,
                "a capped revolution repeats once, not 2 times",
            ),
            (
                PrimitiveFailure::AxisNormalToProfile,
                SM_ERR,
                K::InvalidInput,
                "the revolution axis is square to the profile's plane, so the turn keeps the \
                 profile in that plane and encloses no volume",
            ),
            (
                PrimitiveFailure::SweptFaceNotMade,
                SM_ERR,
                K::Failed,
                "the analytic face could not be built",
            ),
        ];
        for (failure, status, kind, message) in cases {
            let e = SolidError::primitive(op, failure);
            assert_eq!(e.sm_status(), Some(status), "{failure:?}");
            assert_eq!(e.upstream_status(), Some(status), "{failure:?}");
            assert_eq!(super::super::upstream_status(&e), Some(status));
            assert_eq!(e.kind(), kind, "{failure:?}");
            assert_eq!(e.primitive_failure(), Some(&failure));
            assert_eq!(
                e.is_defect(),
                matches!(failure, PrimitiveFailure::MergeGaveNoBrep),
                "{failure:?}"
            );
            assert!(!e.is_refusal(), "{failure:?}");
            assert_eq!(e.to_string(), format!("{op}: {message}"));
        }
        // a caught error stays the cause: it decides defect, and the status stays the site's
        // (`SM_ERR`), not the cause's (`SM_ERR_NULL_POINTER`)
        let why = "a step the kernel got wrong";
        let caught = SolidError::primitive_broken_link(op, why);
        let e = Failure::new(op, PrimitiveFailure::PolygonSideNotMade)
            .caused_by(caught)
            .into_error();
        assert!(e.is_defect(), "{e}");
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert_eq!(e.kind(), K::Failed);
        // a broken link of the kernel's own is a defect keeping `SM_ERR_NULL_POINTER`
        let link = SolidError::primitive_broken_link(op, why);
        assert!(link.is_defect(), "{link}");
        assert_eq!(link.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(
            link.primitive_failure(),
            Some(&PrimitiveFailure::Defect { why })
        );
        assert_eq!(link.to_string(), format!("{op}: stage_failed: {why}"));
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
