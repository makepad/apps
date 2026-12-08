
    use super::*;

    #[test]
    fn signed_access_and_blocks() {
        let mut a = alloc(2, 0.0, "t").unwrap();
        put(&mut a, 2, 4.0, "t").unwrap();
        assert_eq!(at(&a, 2, "t").unwrap(), 4.0);
        assert!(at(&a, -1, "t").is_err());
        assert!(put(&mut a, 3, 0.0, "t").is_err());
        assert!(alloc(-1, 0.0, "t").unwrap().is_empty());
        assert_eq!(hi(&a, "t", "empty").unwrap(), 2);
        assert!(hi::<f64>(&[], "t", "empty").is_err());
        assert_eq!(head(&a, 1, "t").unwrap().len(), 2);
        let mut g = alloc2(1, 2, 0_i64, "t").unwrap();
        put2(&mut g, 1, 2, 9, "t").unwrap();
        assert_eq!(at2(&g, 1, 2, "t").unwrap(), 9);
        assert!(at2(&g, 2, 0, "t").is_err());
        // A block row index may run into the next row, as upstream's B[i][j].
        let mut b = Block::new(1, 1, "t").unwrap();
        b.set(0, 2, 3.0, "t").unwrap();
        assert_eq!(b.get(1, 0, "t").unwrap(), 3.0);
        assert!(b.get(1, 2, "t").is_err());
    }

    #[test]
    fn matrix_slots_wrap_rows() {
        let mut cm = full(1, 1, 1, "t").unwrap();
        mset(&mut cm, 0, 2, 5.0, "t").unwrap();
        assert_eq!(mget(&cm, 1, 0, "t").unwrap(), 5.0);
        assert!(mget(&cm, -1, 0, "t").is_err());
    }

    #[test]
    fn huge_sizes_fail_softly() {
        // Upstream's failed N_Malloc is NL_MEM_ERR; the port must not abort.
        assert!(matches!(
            alloc(1_i64 << 61, 0.0, "t"),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
        assert!(add(i64::MAX, 1, "t").is_err());
        assert!(mul(2, i64::MAX, "t").is_err());
        assert_eq!(add(2, 3, "t").unwrap(), 5);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
