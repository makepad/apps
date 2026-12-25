
    use super::optional_check;
    use crate::error::SolidError;

    #[test]
    fn optional_check_maps_non_cancel_errors_and_propagates_cancellation() {
        assert_eq!(optional_check(Ok(42)).unwrap(), Some(42));
        let non_cancel = SolidError::invalid_input("test", "failed check");
        assert_eq!(optional_check::<i32>(Err(non_cancel)).unwrap(), None);

        let cancelled = SolidError::cancelled("test");
        assert!(optional_check::<i32>(Err(cancelled))
            .unwrap_err()
            .is_cancelled());

        let out_of_fuel = SolidError::OutOfFuel {
            operation: "test",
            spent: 1,
            limit: 1,
        };
        assert!(optional_check::<i32>(Err(out_of_fuel))
            .unwrap_err()
            .is_cancelled());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
