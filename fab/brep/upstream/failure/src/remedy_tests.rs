
    use super::*;
    use crate::{Bound, FitMeasure, Response};

    fn fit(size: f64) -> Fit<u32> {
        Fit::closed(size, FitMeasure::Radius, Bound::AtMost, Some(3))
    }

    /// Every kind's remedy with no fit, one row per kind, in the order of the enum.
    const NO_FIT: &[(ErrorKind, Option<Remedy<u32>>)] = {
        use ErrorKind as K;
        use InputChange as C;
        const RESIZE: Option<Remedy<u32>> = Some(Remedy::Resize { fit: None });
        const UNSUPPORTED: Option<Remedy<u32>> = Some(Remedy::Unsupported);
        const REPORT: Option<Remedy<u32>> = Some(Remedy::Report);
        &[
            (K::InvalidInput, None),
            (K::NotFound, None),
            (K::Degenerate, None),
            (K::NotConverged, None),
            (K::Unsupported, UNSUPPORTED),
            (K::Failed, None),
            (K::Missing, None),
            (K::OutsideDomain, None),
            (K::NotWithinTolerance, None),
            (K::PortInvariant, REPORT),
            (K::Unported, UNSUPPORTED),
            (K::Cancelled, None),
            (K::PreparationRequired, None),
            (K::FaceTrimsUnavailable, None),
            (K::OutOfFuel, Some(Remedy::MoreFuel)),
            (K::FilletTooLarge, RESIZE),
            (K::BallDoesNotFit, RESIZE),
            (K::RailLeavesFace, UNSUPPORTED),
            (K::FaceConsumed, RESIZE),
            (K::BandsOverlap, RESIZE),
            (K::BallsFold, RESIZE),
            (K::ChamferOffsetFolds, RESIZE),
            (K::CutsThePart, RESIZE),
            (K::BreaksThrough, RESIZE),
            (K::BallOffsetCollapses, RESIZE),
            (K::CornersTakeWholeEdge, RESIZE),
            (K::RunsIntoMaterial, RESIZE),
            (K::CliffOverflowRefused, RESIZE),
            (K::CliffEndFaceNotPlanar, RESIZE),
            (K::CliffOverflowShape, RESIZE),
            (K::CliffSubtractionLeavesNoSolid, REPORT),
            (K::CreaseAcrossTangentEdge, RESIZE),
            (K::RailBelowResolution, RESIZE),
            (K::RailPastAxis, RESIZE),
            (K::JoinOffsetsDiffer, RESIZE),
            (K::StripBelowResolution, RESIZE),
            (K::EndPastSideEdge, RESIZE),
            (K::EndOverflowsSideEdge, RESIZE),
            (K::EndRollsIntoSmoothEnd, RESIZE),
            (K::EndAtSeamVertex, RESIZE),
            (K::StationDidNotConverge, REPORT),
            (K::TrimLeaks, REPORT),
            (K::StageFailed, REPORT),
            (
                K::TangentContinuationEnd,
                Some(Remedy::ChangeInput {
                    what: C::AlsoBlend { edge: None },
                }),
            ),
            (K::OverflowKeepsNothing, RESIZE),
            (K::RemovalNotExact, UNSUPPORTED),
            (K::NotARemovableFillet, UNSUPPORTED),
            (
                K::SideEdgeDegenerate,
                Some(Remedy::ChangeInput {
                    what: C::RegularSideEdge,
                }),
            ),
            (
                K::SplitEndNotPlanar,
                Some(Remedy::ChangeInput {
                    what: C::PlanarSplitEndSupport,
                }),
            ),
            (K::CornerEdgesNotComputed, None),
            (K::SetbackTooShort, RESIZE),
            (K::OffsetFolds, RESIZE),
            (K::OffsetWallsTouch, UNSUPPORTED),
            (K::OffsetLoopsCross, UNSUPPORTED),
            (K::OffsetEdgeVanishes, UNSUPPORTED),
            (K::OffsetCollapses, RESIZE),
        ]
    };

    

    /// A fit that names a size is the remedy of every kind but a defect and a stop, and it is
    /// carried whole (its bound, whether it builds, its edge). A fit that names no size (0,
    /// negative or not finite) leaves a sized kind with no remedy and every other kind with
    /// its own, as a check that found no size builds does.
    #[test]
    fn a_fit_that_names_a_size_is_the_remedy() {
        let open = Fit::open(2.0, FitMeasure::Setback, Bound::AtLeast, Some(5_u32));
        for &(kind, no_fit) in NO_FIT {
            let stays = kind.is_defect() || kind.response() == Response::Stopped;
            for f in [fit(1.5), open] {
                let resize = Some(Remedy::Resize { fit: Some(f) });
                let want = if stays { no_fit } else { resize };
                assert_eq!(kind.remedy(Some(f)), want, "{kind:?} {f:?}");
            }
            let zero = if kind.sized() { None } else { no_fit };
            for size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
                assert_eq!(kind.remedy(Some(fit(size))), zero, "{kind:?} {size}");
            }
            assert_eq!(kind.remedy_where_none_builds::<u32>(), zero, "{kind:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
