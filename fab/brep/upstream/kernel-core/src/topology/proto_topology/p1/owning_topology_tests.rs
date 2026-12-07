
    use super::*;

    /// Linking with an object missing is an `SM_ERR` that says so.
    #[test]
    fn inserting_without_an_object_is_a_typed_failure() {
        let mut records = crate::topology::topology::NotifyRecords::new();
        let e = OwningTopology::default()
            .insert_after(&mut records, None, None)
            .unwrap_err();
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.operation(), OP_INSERT_AFTER);
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NothingToLink));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
