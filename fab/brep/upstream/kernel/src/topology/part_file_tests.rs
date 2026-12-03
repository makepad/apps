
    use super::*;

    fn scan(line: &str, prefix: &str) -> Option<i64> {
        scan_long(line.as_bytes(), prefix.as_bytes())
    }

    #[test]
    fn scan_long_follows_sscanf() {
        let p1 = "//   (1) ";
        assert_eq!(scan("//   (1) 32000000 Curves", p1), Some(32_000_000));
        assert_eq!(scan("//  (1)   -7 x", p1), Some(-7));
        assert_eq!(scan("// (2) 5", p1), None);
        assert_eq!(scan("   12 // Total", ""), Some(12));
        assert_eq!(scan("x", ""), None);
        assert_eq!(scan("", ""), None);
        assert_eq!(scan("99999999999999999999", ""), Some(i64::MAX));
        assert_eq!(scan("-99999999999999999999", ""), Some(i64::MIN));
    }

    #[test]
    fn getline_follows_libstdcxx() {
        let mut s = InputStream::new(b"ab\n\ncd".to_vec());
        assert_eq!(s.getline(MAXSIZE), b"ab");
        assert!(s.good());
        assert_eq!(s.getline(MAXSIZE), b"");
        assert!(s.good());
        assert_eq!(s.getline(MAXSIZE), b"cd");
        assert!(s.eof());
        assert!(!s.fail());
        assert_eq!(s.getline(MAXSIZE), b"");
        assert!(s.fail());

        // a full buffer before the newline fails and leaves the rest
        let mut s = InputStream::new(b"abcdef\n".to_vec());
        assert_eq!(s.getline(4), b"abc");
        assert!(s.fail());
        // exactly n - 1 bytes then the newline is fine
        let mut s = InputStream::new(b"abc\nx".to_vec());
        assert_eq!(s.getline(4), b"abc");
        assert!(s.good());
    }

    /// Typed identities, one per object, as production readers give them.
    fn key_of(_: usize, e: EntityRef) -> ObjectRef {
        crate::topology::loopuse::notify_ref(e)
    }

    fn read(text: &str) -> Result<Part> {
        let mut k = Kernel::default();
        let mut store = AttributeStore::new();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut env = PartEnv {
            attributes: &mut store,
            key_of: &key_of,
            records: &mut records,
            next_key: 1 << 50,
        };
        let data = text.as_bytes().to_vec();
        read_part_from_file(&mut k, data, FileType::Ascii, &mut env)
    }

    const HEAD: &str = "//[Output Summary]\n//   (1) 32000000 Curves\n//   (2) 0 Surfaces\n";

    #[test]
    fn empty_part_reads() -> Result<()> {
        let text = format!(
            "{HEAD}//   (3) 2 Boolean Tree Nodes\n//   (4) 0 Breps\n\n// Boolean Trees\n\
             7\n-3\n\n\n\n0 // Total number of attributes\n"
        );
        let part = read(&text)?;
        assert!(part.curves.is_empty());
        assert!(part.surfaces.is_empty());
        assert!(part.breps.is_empty());
        assert_eq!(part.boolean_tree_nodes, vec![7, -3]);
        Ok(())
    }

    #[test]
    fn counts_beyond_the_input_are_rejected() {
        let text = "//[Output Summary]\n//   (1) 32999999 Curves\n";
        assert!(matches!(read(text), Err(SolidError::InvalidInput { .. })));
        let text = format!("{HEAD}//   (3) 0 Boolean Tree Nodes\n//   (4) 9000000000 Breps\n");
        assert!(matches!(read(&text), Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn counted_loops_fail_closed() {
        // four tree nodes declared, the stream ends after two
        let text = format!(
            "{HEAD}//   (3) 4 Boolean Tree Nodes\n//   (4) 0 Breps\n\n// Boolean Trees\n7\n-3"
        );
        assert!(matches!(read(&text), Err(SolidError::InvalidInput { .. })));
        // more B-reps than the cap
        let text = format!("{HEAD}//   (3) 0 Boolean Tree Nodes\n//   (4) 100001 Breps\n");
        assert!(matches!(read(&text), Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn attribute_past_the_table_is_rejected() {
        let text = format!(
            "{HEAD}//   (3) 0 Boolean Tree Nodes\n//   (4) 0 Breps\n\n// Boolean Trees\n\n\n\n\
             1 // Total number of attributes\n\nAttribute #0\n100 0 0 3 0\n1 2 3\n"
        );
        assert!(matches!(read(&text), Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn create_attribute_by_id() -> Result<()> {
        let rgb = [0.5, 0.25, 1.0];
        let c = create_attribute(ids::COLOR, 0, &[], &rgb, &[])?;
        assert_eq!(c.vector3d_value(), Some(Vec3::new(0.5, 0.25, 1.0)));
        assert!(create_attribute(ids::COLOR, 0, &[], &[0.5], &[]).is_err());
        let tag = [1, 2, 3, 4, 5, 6, 7, 8];
        let t = create_attribute(ids::TAG, 1, &tag, &[], &[])?;
        assert_eq!(t.behavior(), Behavior::Reference);
        assert!(create_attribute(ids::TAG, 0, &[1, 2], &[], &[]).is_err());
        let g = create_attribute(5000, 3, &[9], &[1.5], b"ab")?;
        assert_eq!(g.attribute_id(), 5000);
        assert!(create_attribute(5000, 9, &[], &[], &[]).is_err());
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
