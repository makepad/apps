
    use super::*;

    /// A drop onto a candidate curve that stopped proves nothing: no sharp curve is then a
    /// named stop, never the refusal (#15034 rule 5).
    #[test]
    fn no_sharp_curve_is_refused_only_when_every_drop_converged() {
        let undecided = no_sharp_curve(true);
        assert_eq!(
            undecided.blend_failure(),
            Some(&BlendFailure::RemovalStopped(
                RemovalStop::SharpCurveNotDecided
            ))
        );
        assert!(!undecided.is_defect() && !undecided.is_refusal());
        let refused = no_sharp_curve(false);
        assert_eq!(
            refused.blend_failure(),
            Some(&BlendFailure::RemovalRefused(R::TangentSurfacesDoNotMeet))
        );
        assert!(refused.is_refusal() && !refused.is_defect());
        assert_eq!(undecided.upstream_status(), refused.upstream_status());
    }

    /// A curved seam with no crossing found is not proved to stop short of the sharp edge:
    /// a named stop, never a refusal.
    #[test]
    fn a_curved_seam_without_a_crossing_is_a_named_stop() {
        let e = curved_seam_without_crossing();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::RemovalStopped(
                RemovalStop::SeamContinuationNotFound
            ))
        );
        assert!(!e.is_defect() && !e.is_refusal());
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
    }

    /// A removal whose face is already gone (an earlier call of the same removal took it)
    /// names the missing face to delete, as upstream's `NER` (`SM_ERR_NULL_POINTER`): the
    /// public `remove_face` reaches it, so it is not a defect.
    #[test]
    fn a_removal_without_its_face_names_it() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let mut removal = RingFilletRemoval::new(FaceId::from_index(0), 1e-6);
        removal.face_to_delete = None;
        let e = removal.collect_ring_topology(&k, &mut b).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::RemovalInputMissing(
                RemovalInput::FaceToDelete
            ))
        );
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR_NULL_POINTER));
        assert!(!e.is_defect() && !e.is_refusal());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
