
    use super::*;

    #[test]
    fn signed_access() {
        let mut a = [1.0, 2.0, 3.0];
        assert_eq!(get(&a, 2, "t").unwrap(), 3.0);
        assert!(get(&a, -1, "t").is_err());
        assert!(get(&a, 3, "t").is_err());
        set(&mut a, 0, 5.0, "t").unwrap();
        assert_eq!(a[0], 5.0);
        assert!(set(&mut a, -1, 0.0, "t").is_err());
        let mut b = [[0_i64; 2]; 2];
        set2(&mut b, 1, 1, 7, "t").unwrap();
        assert_eq!(get2(&b, 1, 1, "t").unwrap(), 7);
        assert!(get2(&b, 2, 0, "t").is_err());
        assert!(set2(&mut b, 0, 2, 1, "t").is_err());
    }

    #[test]
    fn storage_sizes() {
        assert_eq!(storage::<f64>(2, "t").unwrap(), vec![0.0; 3]);
        assert!(storage::<f64>(-1, "t").is_err());
        assert_eq!(sx(4, "t").unwrap(), 4);
        assert!(ux(-1, "t").is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
