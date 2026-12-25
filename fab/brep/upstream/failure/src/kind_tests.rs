
    use super::*;

    /// Every kind's code and name, pinned: a code or name never changes meaning once
    /// released. A new kind adds its row here and in the registry (`kinds.txt`):
    /// `the_registry_lists_every_kind` reads the enum as written and fails without both.
    const PINNED: &[(ErrorKind, u16, &str)] = &[
        (ErrorKind::InvalidInput, 1, "invalid_input"),
        (ErrorKind::NotFound, 2, "not_found"),
        (ErrorKind::Degenerate, 3, "degenerate"),
        (ErrorKind::NotConverged, 4, "not_converged"),
        (ErrorKind::Unsupported, 5, "unsupported"),
        (ErrorKind::Failed, 6, "failed"),
        (ErrorKind::Missing, 7, "missing"),
        (ErrorKind::OutsideDomain, 8, "outside_domain"),
        (ErrorKind::NotWithinTolerance, 9, "not_within_tolerance"),
        (ErrorKind::PortInvariant, 90, "port_invariant"),
        (ErrorKind::Unported, 91, "unported"),
        (ErrorKind::Cancelled, 92, "cancelled"),
        (ErrorKind::PreparationRequired, 93, "preparation_required"),
        (
            ErrorKind::FaceTrimsUnavailable,
            94,
            "face_trims_unavailable",
        ),
        (ErrorKind::OutOfFuel, 95, "out_of_fuel"),
        (ErrorKind::FilletTooLarge, 100, "fillet_too_large"),
        (ErrorKind::BallDoesNotFit, 101, "ball_does_not_fit"),
        (ErrorKind::RailLeavesFace, 102, "rail_leaves_face"),
        (ErrorKind::FaceConsumed, 103, "face_consumed"),
        (ErrorKind::BandsOverlap, 104, "bands_overlap"),
        (ErrorKind::BallsFold, 105, "balls_fold"),
        (ErrorKind::ChamferOffsetFolds, 106, "chamfer_offset_folds"),
        (ErrorKind::CutsThePart, 107, "cuts_the_part"),
        (ErrorKind::BreaksThrough, 108, "breaks_through"),
        (ErrorKind::BallOffsetCollapses, 109, "ball_offset_collapses"),
        (
            ErrorKind::CornersTakeWholeEdge,
            110,
            "corners_take_whole_edge",
        ),
        (ErrorKind::RunsIntoMaterial, 111, "runs_into_material"),
        (
            ErrorKind::CliffOverflowRefused,
            112,
            "cliff_overflow_refused",
        ),
        (
            ErrorKind::CliffEndFaceNotPlanar,
            113,
            "cliff_end_face_not_planar",
        ),
        (ErrorKind::CliffOverflowShape, 114, "cliff_overflow_shape"),
        (
            ErrorKind::CliffSubtractionLeavesNoSolid,
            115,
            "cliff_subtraction_leaves_no_solid",
        ),
        (
            ErrorKind::CreaseAcrossTangentEdge,
            116,
            "crease_across_tangent_edge",
        ),
        (ErrorKind::RailBelowResolution, 117, "rail_below_resolution"),
        (ErrorKind::RailPastAxis, 118, "rail_past_axis"),
        (ErrorKind::JoinOffsetsDiffer, 119, "join_offsets_differ"),
        (
            ErrorKind::StripBelowResolution,
            120,
            "strip_below_resolution",
        ),
        (ErrorKind::EndPastSideEdge, 121, "end_past_side_edge"),
        (
            ErrorKind::EndOverflowsSideEdge,
            122,
            "end_overflows_side_edge",
        ),
        (
            ErrorKind::EndRollsIntoSmoothEnd,
            123,
            "end_rolls_into_smooth_end",
        ),
        (ErrorKind::EndAtSeamVertex, 124, "end_at_seam_vertex"),
        (
            ErrorKind::StationDidNotConverge,
            125,
            "station_did_not_converge",
        ),
        (ErrorKind::TrimLeaks, 126, "trim_leaks"),
        (ErrorKind::StageFailed, 127, "stage_failed"),
        (
            ErrorKind::TangentContinuationEnd,
            128,
            "tangent_continuation_end",
        ),
        (
            ErrorKind::OverflowKeepsNothing,
            129,
            "overflow_keeps_nothing",
        ),
        (ErrorKind::RemovalNotExact, 130, "removal_not_exact"),
        (
            ErrorKind::NotARemovableFillet,
            131,
            "not_a_removable_fillet",
        ),
        (ErrorKind::SideEdgeDegenerate, 132, "side_edge_degenerate"),
        (ErrorKind::SplitEndNotPlanar, 133, "split_end_not_planar"),
        (
            ErrorKind::CornerEdgesNotComputed,
            134,
            "corner_edges_not_computed",
        ),
        (ErrorKind::SetbackTooShort, 135, "setback_too_short"),
        (ErrorKind::OffsetFolds, 200, "offset_folds"),
        (ErrorKind::OffsetWallsTouch, 201, "offset_walls_touch"),
        (ErrorKind::OffsetLoopsCross, 202, "offset_loops_cross"),
        (ErrorKind::OffsetEdgeVanishes, 203, "offset_edge_vanishes"),
        (ErrorKind::OffsetCollapses, 204, "offset_collapses"),
    ];

    /// Every kind's code and name, pinned: a code or name never changes meaning once
    /// released. A new kind adds its row here (the match below does not compile without it).
    #[test]
    fn every_kind_keeps_its_code_and_name() {
        let row = |k: ErrorKind| -> usize {
            match k {
                ErrorKind::InvalidInput => 0,
                ErrorKind::NotFound => 1,
                ErrorKind::Degenerate => 2,
                ErrorKind::NotConverged => 3,
                ErrorKind::Unsupported => 4,
                ErrorKind::Failed => 5,
                ErrorKind::Missing => 6,
                ErrorKind::OutsideDomain => 7,
                ErrorKind::NotWithinTolerance => 8,
                ErrorKind::PortInvariant => 9,
                ErrorKind::Unported => 10,
                ErrorKind::Cancelled => 11,
                ErrorKind::PreparationRequired => 12,
                ErrorKind::FaceTrimsUnavailable => 13,
                ErrorKind::OutOfFuel => 14,
                ErrorKind::FilletTooLarge => 15,
                ErrorKind::BallDoesNotFit => 16,
                ErrorKind::RailLeavesFace => 17,
                ErrorKind::FaceConsumed => 18,
                ErrorKind::BandsOverlap => 19,
                ErrorKind::BallsFold => 20,
                ErrorKind::ChamferOffsetFolds => 21,
                ErrorKind::CutsThePart => 22,
                ErrorKind::BreaksThrough => 23,
                ErrorKind::BallOffsetCollapses => 24,
                ErrorKind::CornersTakeWholeEdge => 25,
                ErrorKind::RunsIntoMaterial => 26,
                ErrorKind::CliffOverflowRefused => 27,
                ErrorKind::CliffEndFaceNotPlanar => 28,
                ErrorKind::CliffOverflowShape => 29,
                ErrorKind::CliffSubtractionLeavesNoSolid => 30,
                ErrorKind::CreaseAcrossTangentEdge => 31,
                ErrorKind::RailBelowResolution => 32,
                ErrorKind::RailPastAxis => 33,
                ErrorKind::JoinOffsetsDiffer => 34,
                ErrorKind::StripBelowResolution => 35,
                ErrorKind::EndPastSideEdge => 36,
                ErrorKind::EndOverflowsSideEdge => 37,
                ErrorKind::EndRollsIntoSmoothEnd => 38,
                ErrorKind::EndAtSeamVertex => 39,
                ErrorKind::StationDidNotConverge => 40,
                ErrorKind::TrimLeaks => 41,
                ErrorKind::StageFailed => 42,
                ErrorKind::TangentContinuationEnd => 43,
                ErrorKind::OverflowKeepsNothing => 44,
                ErrorKind::RemovalNotExact => 45,
                ErrorKind::NotARemovableFillet => 46,
                ErrorKind::SideEdgeDegenerate => 47,
                ErrorKind::SplitEndNotPlanar => 48,
                ErrorKind::CornerEdgesNotComputed => 49,
                ErrorKind::SetbackTooShort => 50,
                ErrorKind::OffsetFolds => 51,
                ErrorKind::OffsetWallsTouch => 52,
                ErrorKind::OffsetLoopsCross => 53,
                ErrorKind::OffsetEdgeVanishes => 54,
                ErrorKind::OffsetCollapses => 55,
            }
        };
        for (i, &(kind, code, name)) in PINNED.iter().enumerate() {
            assert_eq!(row(kind), i, "{kind:?} is listed once, in order");
            assert_eq!(kind.code(), code, "{kind:?}");
            assert_eq!(kind.name(), name, "{kind:?}");
            assert_eq!(kind.to_string(), name);
        }
        assert!(
            PINNED.windows(2).all(|w| w[0].1 < w[1].1),
            "codes are unique and ascending"
        );
        // the blend's classes: 101 to 127 are the record's numbers less 200, with no gap; 128
        // to 135 follow them
        let blend: Vec<u16> = PINNED
            .iter()
            .map(|r| r.1)
            .filter(|c| (101..200).contains(c))
            .collect();
        assert_eq!(blend, (101..=135).collect::<Vec<u16>>());
        // 134, a step of the executive that failed at a corner's edges, classes nothing, as the
        // executive's other steps (Failed) do not: the cause it keeps decides
        let corner = ErrorKind::CornerEdgesNotComputed;
        assert!(
            !corner.is_defect()
                && !corner.is_refusal()
                && !corner.sized()
                && !corner.is_port_failure()
        );
        // defects, refusals and the sized ones
        let defects = [115, 125, 126, 127];
        let unsized_refusals = [102, 128, 130, 131, 132, 133];
        for &(kind, code, _) in PINNED
            .iter()
            .filter(|r| (101..=133).contains(&r.1) || r.1 == 135)
        {
            assert_eq!(kind.is_defect(), defects.contains(&code), "{kind:?}");
            assert_eq!(kind.is_refusal(), !defects.contains(&code), "{kind:?}");
            assert_eq!(
                kind.sized(),
                !defects.contains(&code) && !unsized_refusals.contains(&code),
                "{kind:?}"
            );
            assert!(!kind.is_port_failure(), "{kind:?}");
        }
        // 128, a round that ends where its edge runs on tangentially, is refused whatever its
        // size (the way out is to blend the edge it runs on into with it): it is not sized (the
        // kernel's `a_tangent_continuation_end_offers_no_size` checks its failure offers no size)
        let tangent = ErrorKind::TangentContinuationEnd;
        assert_eq!(tangent.code(), 128);
        assert!(tangent.is_refusal() && !tangent.sized());
        assert!(ErrorKind::OffsetFolds.sized() && ErrorKind::OffsetCollapses.sized());
        assert!(ErrorKind::FilletTooLarge.sized());
        assert!(ErrorKind::PortInvariant.is_defect());
        for kind in [
            ErrorKind::Failed,
            ErrorKind::Missing,
            ErrorKind::Unported,
            ErrorKind::Cancelled,
            ErrorKind::OutOfFuel,
        ] {
            assert!(
                !kind.is_defect() && !kind.is_refusal() && !kind.sized(),
                "{kind:?}"
            );
        }
    }

    /// `is_defect`'s list as it stood before `response`, copied unchanged.
    const DEFECTS: &[ErrorKind] = &[
        ErrorKind::CliffSubtractionLeavesNoSolid,
        ErrorKind::StationDidNotConverge,
        ErrorKind::TrimLeaks,
        ErrorKind::StageFailed,
        ErrorKind::PortInvariant,
    ];

    /// `is_refusal`'s list as it stood before `response`, copied unchanged.
    const REFUSALS: &[ErrorKind] = &[
        ErrorKind::FilletTooLarge,
        ErrorKind::BallDoesNotFit,
        ErrorKind::RailLeavesFace,
        ErrorKind::FaceConsumed,
        ErrorKind::BandsOverlap,
        ErrorKind::BallsFold,
        ErrorKind::ChamferOffsetFolds,
        ErrorKind::CutsThePart,
        ErrorKind::BreaksThrough,
        ErrorKind::BallOffsetCollapses,
        ErrorKind::CornersTakeWholeEdge,
        ErrorKind::RunsIntoMaterial,
        ErrorKind::CliffOverflowRefused,
        ErrorKind::CliffEndFaceNotPlanar,
        ErrorKind::CliffOverflowShape,
        ErrorKind::CreaseAcrossTangentEdge,
        ErrorKind::RailBelowResolution,
        ErrorKind::RailPastAxis,
        ErrorKind::JoinOffsetsDiffer,
        ErrorKind::StripBelowResolution,
        ErrorKind::EndPastSideEdge,
        ErrorKind::EndOverflowsSideEdge,
        ErrorKind::EndRollsIntoSmoothEnd,
        ErrorKind::EndAtSeamVertex,
        ErrorKind::TangentContinuationEnd,
        ErrorKind::OverflowKeepsNothing,
        ErrorKind::RemovalNotExact,
        ErrorKind::NotARemovableFillet,
        ErrorKind::SideEdgeDegenerate,
        ErrorKind::SplitEndNotPlanar,
        ErrorKind::SetbackTooShort,
        ErrorKind::OffsetFolds,
        ErrorKind::OffsetWallsTouch,
        ErrorKind::OffsetLoopsCross,
        ErrorKind::OffsetEdgeVanishes,
        ErrorKind::OffsetCollapses,
    ];

    /// The refusals `sized` left out before `response`, copied unchanged.
    const NOT_SIZED: &[ErrorKind] = &[
        ErrorKind::RailLeavesFace,
        ErrorKind::TangentContinuationEnd,
        ErrorKind::RemovalNotExact,
        ErrorKind::NotARemovableFillet,
        ErrorKind::SideEdgeDegenerate,
        ErrorKind::SplitEndNotPlanar,
        ErrorKind::OffsetWallsTouch,
        ErrorKind::OffsetLoopsCross,
        ErrorKind::OffsetEdgeVanishes,
    ];

    /// `response` gives every kind the answers `is_defect`, `is_refusal` and `sized` gave
    /// before it (the three lists above, copied as they stood), and its two new answers only to
    /// the kinds that were in none of them: `Stopped` to a cancellation and a spent work budget,
    /// `Unclassed` to the rest.
    #[test]
    fn response_keeps_the_three_lists() {
        for &(kind, _, _) in PINNED {
            let defect = DEFECTS.contains(&kind);
            let refusal = REFUSALS.contains(&kind);
            let sized = refusal && !NOT_SIZED.contains(&kind);
            assert_eq!(kind.is_defect(), defect, "{kind:?}");
            assert_eq!(kind.is_refusal(), refusal, "{kind:?}");
            assert_eq!(kind.sized(), sized, "{kind:?}");
            let response = if defect {
                Response::Defect
            } else if sized {
                Response::Sized
            } else if refusal {
                Response::Refusal
            } else if matches!(kind, ErrorKind::Cancelled | ErrorKind::OutOfFuel) {
                Response::Stopped
            } else {
                Response::Unclassed
            };
            assert_eq!(kind.response(), response, "{kind:?}");
        }
        assert!(
            DEFECTS.iter().all(|k| !REFUSALS.contains(k)),
            "no kind was both"
        );
        assert!(NOT_SIZED.iter().all(|k| REFUSALS.contains(k)));
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
