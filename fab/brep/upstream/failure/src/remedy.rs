//! What to do about a failure: [`Remedy`], a function of the failure's kind and its fit
//! ([`ErrorKind::remedy`]), with the part of the input to change where that is the way out
//! ([`InputChange`]).
//!
//! Upstream: none (solidcore's own; SMLib's statuses carry no remedy).
//!
//! The remedy is derived, never stored: every value it holds is the kind's fixed remedy or the
//! fit the refusing check computed, both of which the failure already carries.

use crate::{ErrorKind, Fit};

/// What to do about a failure, for the edge `E` of the caller's body a part of it names (the
/// kernel's `error::Remedy` is this with its `TargetEdge`; this crate names no topology).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Remedy<E> {
    /// Ask a different size. `fit` is the size that meets the refusing check, with which way
    /// a size must move to it and whether that size itself meets the check; `None` when the
    /// refusal is one a size is the way out of but the failure names no size.
    Resize {
        /// The size the refusing check computed, when it computed one.
        fit: Option<Fit<E>>,
    },
    /// Change this part of the input.
    ChangeInput {
        /// What to change.
        what: InputChange<E>,
    },
    /// This kernel does not build it. The failure's cause says what.
    Unsupported,
    /// Run again with a larger work budget.
    MoreFuel,
    /// The kernel is at fault. Report it with the input and the failure's kind.
    Report,
}

/// The part of the input to change ([`Remedy::ChangeInput`]), for the edge `E` of the
/// caller's body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InputChange<E> {
    /// Blend the edge the blend's edge runs on into tangentially too, so the blend does not
    /// end there ([`ErrorKind::TangentContinuationEnd`]). `edge` is that edge, when the
    /// failure names it.
    AlsoBlend {
        /// The edge to blend too.
        edge: Option<E>,
    },
    /// Give the blend's split end a planar support face ([`ErrorKind::SplitEndNotPlanar`]).
    PlanarSplitEndSupport,
    /// Give the side edge a curve that is regular where the blend ends on it
    /// ([`ErrorKind::SideEdgeDegenerate`]).
    RegularSideEdge,
}

impl ErrorKind {
    /// What to do about a failure of this kind whose refusing check computed `fit`. One arm
    /// per remedy, every kind named and no wildcard, so a new kind does not compile until
    /// someone gives it one.
    ///
    /// - A defect is reported, and a spent work budget is run again with more, whatever size
    ///   a check computed. A cancellation has no remedy: the caller stopped the work.
    /// - Otherwise a fit that names a size (finite and positive) is the remedy:
    ///   [`Remedy::Resize`] with it, whatever the kind.
    /// - A kind a size is the way out of ([`ErrorKind::sized`]) with no fit is a resize with
    ///   no size named. Where its check found that no size builds
    ///   ([`ErrorKind::remedy_where_none_builds`]; a fit that names no size,
    ///   [`Fit::names_a_size`], says the same) it has no remedy: no size builds, and the kind
    ///   names nothing else to change.
    /// - Every other kind has its own: a change of the input it names, or
    ///   [`Remedy::Unsupported`] for a refusal no named change is the way out of and for the
    ///   two kinds whose name says the kernel does not build it ([`ErrorKind::Unsupported`],
    ///   [`ErrorKind::Unported`]). The other kinds that are not classed have none
    ///   ([`crate::Response::Unclassed`]), [`ErrorKind::InvalidInput`] among them: an
    ///   argument the kernel built for itself reports it too, so "change the argument" would
    ///   send a caller to fix an input it did not write.
    #[must_use]
    pub fn remedy<E: Copy>(self, fit: Option<Fit<E>>) -> Option<Remedy<E>> {
        self.rule(fit.is_some(), fit.filter(Fit::names_a_size))
    }

    /// What to do about a failure of this kind whose refusing check found that no size
    /// builds: as [`ErrorKind::remedy`] with a fit that names no size. A kind a size is the way
    /// out of has none; every other kind has its own.
    #[must_use]
    pub fn remedy_where_none_builds<E: Copy>(self) -> Option<Remedy<E>> {
        self.rule(true, None)
    }

    /// The rule of [`ErrorKind::remedy`]: `asked` when the check computed a fit, `sized` that
    /// fit where it names a size.
    fn rule<E: Copy>(self, asked: bool, sized: Option<Fit<E>>) -> Option<Remedy<E>> {
        // the kind's own remedy, unless a fit names a size
        let own = |remedy: Option<Remedy<E>>| match sized {
            Some(fit) => Some(Remedy::Resize { fit: Some(fit) }),
            None => remedy,
        };
        let change = |what| own(Some(Remedy::ChangeInput { what }));
        match self {
            // the kernel's fault: the blend's defect classes, a stage that failed with no
            // reason the kernel names, a port invariant that did not hold
            Self::CliffSubtractionLeavesNoSolid
            | Self::StationDidNotConverge
            | Self::TrimLeaks
            | Self::StageFailed
            | Self::PortInvariant => Some(Remedy::Report),
            // the caller's own stop
            Self::Cancelled => None,
            Self::OutOfFuel => Some(Remedy::MoreFuel),
            // refusals a size that builds is the way out of
            Self::FilletTooLarge
            | Self::BallDoesNotFit
            | Self::FaceConsumed
            | Self::BandsOverlap
            | Self::BallsFold
            | Self::ChamferOffsetFolds
            | Self::CutsThePart
            | Self::BreaksThrough
            | Self::BallOffsetCollapses
            | Self::CornersTakeWholeEdge
            | Self::RunsIntoMaterial
            | Self::CliffOverflowRefused
            | Self::CliffEndFaceNotPlanar
            | Self::CliffOverflowShape
            | Self::CreaseAcrossTangentEdge
            | Self::RailBelowResolution
            | Self::RailPastAxis
            | Self::JoinOffsetsDiffer
            | Self::StripBelowResolution
            | Self::EndPastSideEdge
            | Self::EndOverflowsSideEdge
            | Self::EndRollsIntoSmoothEnd
            | Self::EndAtSeamVertex
            | Self::OverflowKeepsNothing
            | Self::SetbackTooShort
            | Self::OffsetFolds
            | Self::OffsetCollapses => own((!asked).then_some(Remedy::Resize { fit: None })),
            // refusals whose way out is a named change of the input
            Self::TangentContinuationEnd => change(InputChange::AlsoBlend { edge: None }),
            Self::SplitEndNotPlanar => change(InputChange::PlanarSplitEndSupport),
            Self::SideEdgeDegenerate => change(InputChange::RegularSideEdge),
            // what this kernel does not build: a contact line over a cliff, a removal that
            // would continue a face past its geometry or of a face it does not take for a
            // fillet, offset loops that touch or cross, an edge an offset would remove, and a
            // combination it does not support or has not ported
            Self::RailLeavesFace
            | Self::RemovalNotExact
            | Self::NotARemovableFillet
            | Self::OffsetWallsTouch
            | Self::OffsetLoopsCross
            | Self::OffsetEdgeVanishes
            | Self::Unsupported
            | Self::Unported => own(Some(Remedy::Unsupported)),
            // kinds that give no guidance: the caller shows the message
            Self::InvalidInput
            | Self::NotFound
            | Self::Degenerate
            | Self::NotConverged
            | Self::Failed
            | Self::Missing
            | Self::OutsideDomain
            | Self::NotWithinTolerance
            | Self::PreparationRequired
            | Self::FaceTrimsUnavailable
            | Self::CornerEdgesNotComputed => own(None),
        }
    }
}

#[cfg(test)]
#[path = "remedy_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, T1.
