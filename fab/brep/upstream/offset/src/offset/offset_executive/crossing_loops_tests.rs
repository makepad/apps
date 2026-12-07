
    use super::*;

    /// The length test still refuses what it is for: a stretch ending at a crossing, or
    /// running between two vertices, whose ends lie within the tolerance, and NaN. Only an
    /// uncut loop of one edge use (the same vertex node at both ends) passes over it.
    #[test]
    fn only_an_uncut_loop_of_one_edge_passes_the_length_test() {
        let tol = 0.01;
        // a loop of one closed edge use, uncut: its ends meet
        assert!(!stretch_too_short(-3, -3, 0.0, tol));
        // a real defect still caught: ends at crossings, a crossing and a vertex, two
        // vertices of an open edge, all within the tolerance
        assert!(stretch_too_short(0, 1, 0.005, tol));
        assert!(stretch_too_short(-3, 2, 0.01, tol));
        assert!(stretch_too_short(2, -3, 0.0, tol));
        assert!(stretch_too_short(-2, -3, 0.005, tol));
        assert!(stretch_too_short(0, 1, f64::NAN, tol));
        // NaN is refused before the whole-loop exemption
        assert!(stretch_too_short(-3, -3, f64::NAN, tol));
        assert!(stretch_too_short(-3, -3, 0.0, f64::NAN));
        // long enough
        assert!(!stretch_too_short(0, 1, 0.02, tol));
        assert!(!stretch_too_short(-2, -3, 0.02, tol));
    }

    /// The helpers' defects keep the status of the check each replaces and say their own
    /// reason: the trim interval mismatch `SM_ERR_ASSERT_FAILURE`, a missing link, a list
    /// index past the end and a missing tangent `SM_ERR_NULL_POINTER`; all are defects of
    /// this routine with no entity.
    #[test]
    fn the_helpers_defects_keep_the_status_they_replace() {
        use crate::error::ErrorKind;
        let short = [0_u8];
        let cases = [
            (
                trim_interval_mismatch(),
                SM_ERR_ASSERT_FAILURE,
                "an offset edge use's UV trim curve does not span its edge's interval, though \
                 the kernel keeps an edge use's trim curve over its edge's interval",
            ),
            (
                present(None::<u8>, FU_NO_MATE).unwrap_err(),
                SM_ERR_NULL_POINTER,
                FU_NO_MATE,
            ),
            (
                at(&short, 1).unwrap_err(),
                SM_ERR_NULL_POINTER,
                INDEX_PAST_END,
            ),
            (
                present(None::<u8>, EVAL_1ST).unwrap_err(),
                SM_ERR_NULL_POINTER,
                EVAL_1ST,
            ),
        ];
        for (error, status, why) in cases {
            assert_eq!(error.upstream_status(), Some(status), "{error:?}");
            assert_eq!(error.kind(), ErrorKind::StageFailed, "{error:?}");
            assert!(error.is_defect(), "{error:?}");
            assert_eq!(error.operation(), OP, "{error:?}");
            assert_eq!(error.entity(), None, "{error:?}");
            assert_eq!(
                error.offset_failure(),
                Some(&OffsetFailure::Defect { why }),
                "{error:?}"
            );
        }
        assert_eq!(at(&short, 0).ok(), Some(&0));
        assert_eq!(present(Some(7_u8), FU_NO_MATE).ok(), Some(7));
    }

    /// A wall strip's defect reaches the caller with its reason; a strip that cannot be made
    /// for any other reason is skipped, and a strip that is made is kept.
    #[test]
    fn a_wall_strip_defect_is_passed_on_and_other_failures_skip_the_strip() {
        let defect = strip_result::<u8>(present(None, FACE_NO_FACEUSE)).unwrap_err();
        assert!(defect.is_defect(), "{defect:?}");
        assert_eq!(
            defect.offset_failure(),
            Some(&OffsetFailure::Defect {
                why: FACE_NO_FACEUSE
            })
        );
        let failed = SolidError::invalid_input(OP, "no step found");
        assert!(!failed.is_defect());
        assert_eq!(strip_result::<u8>(Err(failed)).ok(), Some(None));
        assert_eq!(strip_result(Ok(7_u8)).ok(), Some(Some(7)));
    }

    /// #22806, #27064: in a local operation, `resolve_crossing_loops` passes over a kept
    /// offset face (its loops are the input's own, and `extend_result_faces_prefix` leaves it
    /// as it is until `restore_kept_edges` restores the original edges and trims) and reads a
    /// face that is not kept. `resolve_crossing_loops_of_face` itself, which the periodic
    /// boundary step calls on the face it rebuilds, reads a kept face too. Here the face has
    /// no surface, which a read reports.
    #[test]
    fn crossing_loops_skip_kept_faces_of_a_local_operation() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::object::ObjectRef;
        use crate::topology::{FaceuseId, RegionId};

        let mut kernel = Kernel::default();
        let mut original = Brep::new();
        let build = || {
            let mut b = Brep::new();
            let shell = b.add_shell().unwrap();
            let face = b.add_face(shell).unwrap();
            (b, face)
        };
        let (mut offset, face_id) = build();
        let mut records = topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let dummy = ObjectRef {
            key: ObjectKey(1),
            type_code: 0,
        };
        let key_of = |_: EntityRef| dummy;
        let curve_ref = |_: EdgeId, _: i64| dummy;
        let source_lists = |_: bool, _: RegionId| [dummy, dummy];
        let mut notifications = OffsetNotifications {
            records: &mut records,
            attributes: &mut attributes,
            original_key_of: &key_of,
            result_key_of: &key_of,
            original_curve_ref: &curve_ref,
            result_curve_ref: &curve_ref,
            boolean_source_lists: &source_lists,
            result_brep: dummy,
            merge_identities: None,
        };

        let source_fu = FaceuseId::from_index(0);
        let mut exec = OffsetExecutive::new(OffsetOperation::LocalOperation, 0.0, 1.0e-6);
        exec.relate_faceuse(source_fu, face_id);
        exec.set_offset_brep(build().0);

        // A face that is not kept is read.
        assert!(exec
            .resolve_crossing_loops(&mut kernel, &mut original, &mut notifications)
            .is_err());

        // A kept face is passed over by the pass, not by the face's own resolution.
        exec.kept_faceuses.insert(source_fu);
        exec.set_offset_brep(build().0);
        assert_eq!(
            exec.resolve_crossing_loops(&mut kernel, &mut original, &mut notifications),
            Ok(())
        );
        assert!(exec
            .resolve_crossing_loops_of_face(
                &mut kernel,
                &mut original,
                &mut offset,
                face_id,
                &mut notifications,
            )
            .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
