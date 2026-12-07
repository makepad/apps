
    use super::*;

    /// A read on a reader opened for nothing names the missing stream, with upstream's
    /// `SM_ERR_NULL_POINTER`.
    #[test]
    fn a_read_without_a_stream_names_it() {
        use crate::error::SM_ERR_NULL_POINTER;
        let named = |r: Result<()>| {
            r.is_err_and(|e| {
                e.topology_failure() == Some(&TopologyFailure::NoInputStream)
                    && e.upstream_status() == Some(SM_ERR_NULL_POINTER)
            })
        };
        let mut db = DatabaseReader::new();
        assert!(named(db.read_longs(1).map(drop)));
        assert!(named(db.read_type(false).map(drop)));
        // An ASCII reader reads the type line from the stream itself.
        let mut ascii = DatabaseReader::with_file_type(FileType::Ascii);
        assert!(named(ascii.read_type(false).map(drop)));
    }

    #[test]
    fn nesting_is_bounded() {
        let mut db = DatabaseReader::new();
        for _ in 0..MAX_READ_NESTING {
            assert!(db.enter_nested("test").is_ok());
        }
        assert!(db.enter_nested("test").is_err());
        db.leave_nested();
        assert!(db.enter_nested("test").is_ok());
    }

    /// Bilinear B-spline surface record (version 30), the innermost surface of the
    /// nesting chains below; it does not count a nesting level.
    const BSPLINE_SURFACE: &str =
        "Object Type 15002\n1 1\n1 1\n0\n0 0 0\n0 3 0\n2 0 0\n2 3 1\n0\n0\n1\n1\n0\n0\n1\n1\n";
    /// One offset surface wrapper (one nesting level), as the reader fuzz builds it.
    const OFFSET_WRAPPER: &str = "Object Type 15400\n0.1\n0\n0\n0\n0\n//base\n";
    /// A surface of revolution whose generator is an iso curve on the next surface
    /// (two nesting levels), as the reader fuzz builds it.
    const REV_ISO_PAIR: &str = "Object Type 15020\n0\n0\n0 0 0\n1 0 0\n0 1 0\n0 0 1 1\n0\n//gen\n\
                                Object Type 14045\nCurve Dim 3\n0\n0.5\n1\n//surf\n";

    /// Reads the surface (type header and record) at the start of `text`.
    fn read_surface(text: &str) -> Result<crate::surface::surface::Surface> {
        let k = crate::kernel::Kernel::default();
        let mut db = DatabaseReader::new();
        db.open_for_read(text.as_bytes().to_vec(), FileType::Ascii);
        let ty = db.read_type(false)?.type_code.unwrap_or_default();
        crate::surface::surface::Surface::read_from_db(&k, ty, &mut db, 30)
    }

    fn is_nesting_error(r: &Result<crate::surface::surface::Surface>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { reason, .. }) if *reason == NESTING_LIMIT_REASON)
    }

    /// `offsets` offset surfaces chained over a B-spline surface.
    fn offset_chain(offsets: usize) -> String {
        let mut text = OFFSET_WRAPPER.repeat(offsets);
        text.push_str(BSPLINE_SURFACE);
        // the line break each offset skips after its base record
        text.push_str(&"\n".repeat(offsets));
        text
    }

    /// `offsets` offset surfaces over `pairs` revolution/iso pairs over a B-spline
    /// surface: `offsets + 2 * pairs` nesting levels.
    fn rev_iso_chain(offsets: usize, pairs: usize) -> String {
        let mut text = OFFSET_WRAPPER.repeat(offsets);
        text.push_str(&REV_ISO_PAIR.repeat(pairs));
        text.push_str(BSPLINE_SURFACE);
        text
    }

    #[test]
    fn offset_surface_chain_reads_to_the_bound() {
        assert_eq!(MAX_READ_NESTING, 32);
        // Each offset wrapper takes two nesting levels (the `Surface::read_from_db`
        // dispatcher and `OffsetSurface::read_from_db` both enter one), so 15 wrappers
        // over the B-spline fit in the bound and 16 do not.
        for depth in [1, 14, 15] {
            let s = read_surface(&offset_chain(depth));
            assert!(s.is_ok(), "depth {depth}: {s:?}");
        }
        for depth in [16, 64, 1000] {
            let s = read_surface(&offset_chain(depth));
            assert!(is_nesting_error(&s), "depth {depth}: {s:?}");
        }
    }

    #[test]
    fn revolution_iso_chain_is_bounded() {
        // An iso curve is not derived from `SmBSplineCurve`, so the innermost surface
        // of revolution rejects its generator once every level has been read: up to
        // the bound the chain fails with that error, past it with the nesting error.
        let not_b_spline = crate::surface::surf_of_revolution::p1::not_b_spline();
        // A revolution/iso pair takes three nesting levels on main's readers, so 10
        // pairs fit in the bound and 11 do not.
        for (offsets, pairs) in [(0, 1), (0, 9), (0, 10)] {
            let s = read_surface(&rev_iso_chain(offsets, pairs));
            assert_eq!(
                s.as_ref().err(),
                Some(&not_b_spline),
                "{} levels",
                offsets + 2 * pairs
            );
        }
        for (offsets, pairs) in [(0, 11), (0, 17), (0, 32), (0, 500)] {
            let s = read_surface(&rev_iso_chain(offsets, pairs));
            assert!(
                is_nesting_error(&s),
                "{} levels: {s:?}",
                offsets + 2 * pairs
            );
        }
    }

    fn ascii(s: &str) -> InputStream {
        InputStream::new(s.as_bytes().to_vec())
    }

    #[test]
    fn swaps() {
        assert_eq!(byte_swap_u16(0x1234), 0x3412);
        assert_eq!(byte_swap_u32(0x1234_5678), 0x7856_3412);
        assert_eq!(byte_swap_u64(0x0102_0304_0506_0708), 0x0807_0605_0403_0201);
        assert_eq!(byte_swap_f64(byte_swap_f64(1.5)), 1.5);
        assert!(!is_big_endian());
    }

    #[test]
    fn binary_reads_and_short_read() {
        let mut data = Vec::new();
        data.extend_from_slice(&(-7i64).to_le_bytes());
        data.extend_from_slice(&2.5f64.to_le_bytes());
        data.extend_from_slice(&1i32.to_le_bytes());
        data.extend_from_slice(&0x0102i16.to_le_bytes());
        data.push(b'x');
        let mut r = DatabaseReader::with_stream(FileType::Binary, InputStream::new(data));
        assert_eq!(r.read_long(), Ok(-7));
        assert_eq!(r.read_double(), Ok(2.5));
        assert_eq!(r.read_boolean(), Ok(1));
        assert_eq!(r.read_short(), Ok(0x0102));
        assert_eq!(r.read_char(), Ok(b'x'));
        assert!(r.in_stream().is_some_and(InputStream::good));
        assert!(r.read_char().is_err());
        let st = r.in_stream().map(InputStream::state);
        assert_eq!(st, Some(IoState::EOF.with(IoState::FAIL)));
        // zero-length reads succeed even on a failed stream
        assert_eq!(r.read_doubles(0), Ok(vec![]));
    }

    #[test]
    fn byte_swapped_reads() {
        let data = 3u64.to_be_bytes().to_vec();
        let mut r = DatabaseReader::with_stream(FileType::ByteSwap, InputStream::new(data));
        assert!(r.byte_swap());
        assert_eq!(r.read_ulong(), Ok(3));
    }

    #[test]
    fn no_stream_is_null_pointer() {
        let mut r = DatabaseReader::new();
        assert!(r
            .read_long()
            .is_err_and(|e| e.upstream_status() == Some(1006)));
        r.go_to_next_line();
    }

    #[test]
    fn ascii_type_header() {
        let mut r = DatabaseReader::with_stream(
            FileType::Ascii,
            ascii("Object Type 14010\r\nCurve Dim 2\r\n0.5\n"),
        );
        let h = r.read_type(true);
        assert_eq!(
            h,
            Ok(TypeHeader {
                type_code: Some(14010),
                dim: Some(2)
            })
        );
        let v = r.in_stream_mut().and_then(InputStream::extract_double);
        assert_eq!(v, Some(0.5));
    }

    #[test]
    fn integer_extraction_rules() {
        let mut s = ascii(" -12 +7 00 x 99999999999999999999 -5");
        assert_eq!(s.extract_long(), Some(-12));
        assert_eq!(s.extract_long(), Some(7));
        assert_eq!(s.extract_long(), Some(0));
        assert!(s.good());
        assert_eq!(s.extract_long(), Some(0));
        assert!(s.fail());
        s.clear();
        let _ = s.extract_word();
        assert_eq!(s.extract_long(), Some(i64::MAX));
        s.clear();
        assert_eq!(s.extract_ulong(), Some(5u64.wrapping_neg()));
        assert!(s.eof());
        assert_eq!(s.extract_long(), None);
        let mut s = ascii("40000 -40000");
        assert_eq!(s.extract_short(), Some(i16::MAX));
        s.clear();
        assert_eq!(s.extract_short(), Some(i16::MIN));
    }

    #[test]
    fn double_extraction_rules() {
        let mut s = ascii("1.5e3 -0.25 1e999 1e+ 7");
        assert_eq!(s.extract_double(), Some(1500.0));
        assert_eq!(s.extract_double(), Some(-0.25));
        assert_eq!(s.extract_double(), Some(f64::MAX));
        s.clear();
        assert_eq!(s.extract_double(), Some(0.0));
        assert!(s.fail());
        s.clear();
        assert_eq!(s.extract_double(), Some(7.0));
        assert!(s.eof());
    }

    #[test]
    fn ignore_get_unget() {
        let mut s = ascii("ab\ncd");
        s.ignore(1, b'\n');
        assert_eq!(s.get(), Some(b'b'));
        s.ignore(MAX_LINE, b'\n');
        assert_eq!(s.get(), Some(b'c'));
        s.unget();
        assert_eq!(s.get(), Some(b'c'));
        s.ignore(MAX_LINE, b'\n');
        assert!(s.eof() && !s.fail());
        assert_eq!(s.get(), None);
        // the delimiter is not consumed once `n` bytes were skipped
        let mut u = ascii("yyy\n");
        u.ignore(3, b'\n');
        assert_eq!((u.position(), u.good()), (3, true));
        let mut t = ascii("z");
        t.unget();
        assert!(t.state().contains(IoState::BAD));
    }

    #[test]
    fn wr47_foreign_endian_read_boolean_vs_read_booleans() {
        assert!(!is_big_endian());
        let values = [1i32, 0i32, 2i32, -1i32, 0x1234_5678i32];
        let mut be_bytes = Vec::new();
        let mut le_bytes = Vec::new();
        for v in values {
            be_bytes.extend_from_slice(&v.to_be_bytes());
            le_bytes.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(&be_bytes[..4], &[0, 0, 0, 1]);

        // Foreign-endian binary stream (`FileType::ByteSwap`): `read_boolean` byte-swaps,
        // reading the same values as `read_booleans` on the same bytes (pinned upstream
        // read `0x0100_0000` for `1`).
        let mut r_single =
            DatabaseReader::with_stream(FileType::ByteSwap, InputStream::new(be_bytes.clone()));
        assert!(r_single.byte_swap());
        let single = [
            r_single.read_boolean().unwrap(),
            r_single.read_boolean().unwrap(),
            r_single.read_boolean().unwrap(),
            r_single.read_boolean().unwrap(),
            r_single.read_boolean().unwrap(),
        ];
        assert_eq!(single, values);

        let mut r_batch =
            DatabaseReader::with_stream(FileType::ByteSwap, InputStream::new(be_bytes));
        assert_eq!(r_batch.read_booleans(values.len()), Ok(values.to_vec()));

        // Native-endian binary stream (`FileType::Binary`, `byte_swap == false`): unswapped.
        let mut r_native =
            DatabaseReader::with_stream(FileType::Binary, InputStream::new(le_bytes));
        assert!(!r_native.byte_swap());
        let got = [
            r_native.read_boolean().unwrap(),
            r_native.read_boolean().unwrap(),
            r_native.read_boolean().unwrap(),
            r_native.read_boolean().unwrap(),
            r_native.read_boolean().unwrap(),
        ];
        assert_eq!(got, values);

        // ASCII mode (`FileType::Ascii`): unaffected even if `set_byte_swap` is toggled on
        // the reader.
        let mut r_ascii =
            DatabaseReader::with_stream(FileType::Ascii, ascii("Object Type 15002\n1\n0\n2\n"));
        r_ascii.set_byte_swap(true);
        assert_eq!(
            r_ascii.read_type(false),
            Ok(TypeHeader {
                type_code: Some(15002),
                dim: None,
            })
        );
        assert_eq!(r_ascii.in_stream_mut().unwrap().extract_int(), Some(1));
        assert_eq!(r_ascii.in_stream_mut().unwrap().extract_int(), Some(0));
        assert_eq!(r_ascii.in_stream_mut().unwrap().extract_int(), Some(2));

        // Downstream record reader (`RegionData::read_from_db`, version 30) reading a
        // big-endian binary record (`num_shells = 1`, `start_shell = 0`, `is_void = 1`):
        // the boolean reads as written (pinned upstream read `0x0100_0000`).
        let mut region_bytes = Vec::new();
        region_bytes.extend_from_slice(&1u64.to_be_bytes());
        region_bytes.extend_from_slice(&0u64.to_be_bytes());
        region_bytes.extend_from_slice(&1i32.to_be_bytes());

        let mut store = crate::geom::attribute::AttributeStore::new();
        let mut all = Vec::new();
        let mut attrs = crate::topology::brep_data::AttributeSink::new(&mut store, &mut all, 0);

        let mut reg = crate::topology::brep_data::RegionData::zeroed();
        let mut db_reg = DatabaseReader::new();
        db_reg.open_for_read(region_bytes, FileType::ByteSwap);
        reg.read_from_db(30, &mut attrs, &mut db_reg, false)
            .unwrap();
        assert_eq!(reg.num_shells, 1);
        assert_eq!(reg.start_shell, 0);
        assert_eq!(reg.is_void, 1);
    }

    #[test]
    fn wr47_byte_swap_32_u16_swaps_the_two_bytes() {
        for (input, swapped) in [
            (0x0000u16, 0x0000u16),
            (0x0001u16, 0x0100u16),
            (0x0100u16, 0x0001u16),
            (0x1234u16, 0x3412u16),
            (0xABCDu16, 0xCDABu16),
            (0xFF00u16, 0x00FFu16),
            (0xFFFFu16, 0xFFFFu16),
        ] {
            assert_eq!(byte_swap_32_u16(input), swapped);
            assert_eq!(byte_swap_32_u16(input), byte_swap_u16(input));
            assert_eq!(byte_swap_32_u16(byte_swap_32_u16(input)), input);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
