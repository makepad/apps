
    use super::*;

    #[test]
    fn bound() {
        assert!(fits::<f64>(MAX_ALLOC_BYTES / 8));
        assert!(!fits::<f64>(MAX_ALLOC_BYTES / 8 + 1));
        assert!(!fits::<f64>(usize::MAX));
        assert!(fits::<()>(MAX_ALLOC_BYTES));
        assert!(!fits::<()>(MAX_ALLOC_BYTES + 1));
        assert_eq!(try_filled(3, 1.5), Some(vec![1.5; 3]));
        assert_eq!(try_filled(1 << 31, 0.0_f64), None);
        let mut v = vec![1_u8];
        assert!(try_reserve_total(&mut v, 10));
        assert!(v.capacity() >= 10);
        assert!(!try_reserve_total(&mut v, MAX_ALLOC_BYTES + 1));
        assert_eq!(v, [1]);
    }

    #[test]
    fn coordinate_bound() {
        assert!(!exceeds_coordinate_bound(1e150));
        assert!(!exceeds_coordinate_bound(-1e150));
        assert!(exceeds_coordinate_bound(1.0000001e150));
        assert!(exceeds_coordinate_bound(-1e300));
        assert!(!exceeds_coordinate_bound(f64::MAX));
        assert!(!exceeds_coordinate_bound(f64::INFINITY));
        assert!(!exceeds_coordinate_bound(f64::NAN));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
