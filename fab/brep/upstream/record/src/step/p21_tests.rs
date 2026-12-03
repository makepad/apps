
    use super::*;

    #[test]
    fn common_face_names_use_decoded_labels_and_ignore_oriented_wrappers() {
        let ex = parse(
            "ISO-10303-21;DATA;
#1=ADVANCED_FACE('  Inspection \\X2\\00E9\\X0\\  ',(),$,.T.);
#2=FACE_SURFACE('Inspection \\X2\\00E9\\X0\\',(),$,.T.);
#3=FACE('Inspection \\X2\\00E9\\X0\\',());
#4=ORIENTED_FACE('Wrapper',*,#1,.F.);
#5=ORIENTED_FACE('',*,#4,.T.);
#6=ORIENTED_FACE('',*,#5,.T.);
#7=ORIENTED_FACE('',*,#6,.T.);
#8=ORIENTED_FACE('',*,#7,.T.);
ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        assert_eq!(
            ex.common_face_name(&[1, 2, 3, 4, 7, 1]),
            Some("Inspection é")
        );
        assert_eq!(
            ex.common_face_name(&[8]),
            None,
            "a fifth oriented wrapper exceeds the bound"
        );
        assert_eq!(
            ex.get(4).unwrap().params()[0].as_str(),
            Some("Wrapper"),
            "source labels are not rewritten"
        );
    }

    #[test]
    fn common_face_names_do_not_guess_missing_mixed_or_invalid_labels() {
        let ex = parse(
            "ISO-10303-21;DATA;
#1=ADVANCED_FACE('Inspection surface',(),$,.T.);
#2=ADVANCED_FACE('Other surface',(),$,.T.);
#3=ADVANCED_FACE('   ',(),$,.T.);
#4=ADVANCED_FACE(' nOnE ',(),$,.T.);
#5=ADVANCED_FACE($,(),$,.T.);
#6=ORIENTED_FACE('',*,#6,.T.);
#7=ORIENTED_FACE('',*,$,.T.);
#8=CARTESIAN_POINT('Inspection surface',(0.,0.,0.));
ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        assert_eq!(ex.common_face_name(&[]), None);
        for id in [2, 3, 4, 5, 6, 7, 8, 999] {
            assert_eq!(ex.common_face_name(&[1, id]), None, "face #{id}");
        }
    }

    #[test]
    fn parses_simple_and_complex() {
        let t = "ISO-10303-21;\nHEADER;FILE_DESCRIPTION((''),'2;1');\nFILE_NAME('a','',(''),(''),'','sys','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;\nDATA;\n#1=CARTESIAN_POINT('p',(0.,1.5E1,-2));\n/* c */ #2=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#3=X('it''s','\\X2\\00E9\\X0\\',$,#1,LENGTH_MEASURE(1.E-3),\"0F\");\nENDSEC;\nEND-ISO-10303-21;\n";
        let ex = parse(t).unwrap();
        assert_eq!(ex.source_bytes, t.len());
        assert_eq!(ex.schemas, vec!["AUTOMOTIVE_DESIGN"]);
        assert_eq!(ex.originating_system, "sys");
        let p = ex.get(1).unwrap();
        assert_eq!(p.name(), "CARTESIAN_POINT");
        let xyz: Vec<f64> = p.params()[1]
            .as_list()
            .unwrap()
            .iter()
            .filter_map(Param::as_f64)
            .collect();
        assert_eq!(xyz, vec![0.0, 15.0, -2.0]);
        let u = ex.get(2).unwrap();
        assert!(u.is_complex() && u.has("SI_UNIT"));
        assert_eq!(u.record("SI_UNIT").unwrap()[0].as_enum(), Some("MILLI"));
        let x = ex.get(3).unwrap().params();
        assert_eq!(x[0].as_str(), Some("it's"));
        assert_eq!(x[1].as_str(), Some("\u{e9}"));
        assert_eq!(x[2], Param::Null);
        assert_eq!(x[3].as_ref_id(), Some(1));
        assert_eq!(x[4].as_f64(), Some(1e-3));
    }

    /// A DATA section holding `data`, with no header.
    fn data(data: &str) -> String {
        format!("ISO-10303-21;DATA;{data}ENDSEC;END-ISO-10303-21;")
    }

    /// #11650: the header is metadata, so a malformed record in it must not stop the import.
    #[test]
    fn a_malformed_header_record_is_skipped() {
        let t = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION((''), '2;1');1');

FILE_NAME('','',(''),(''),'','sys','');

FILE_SCHEMA (('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=CARTESIAN_POINT('p',(0.,1.,2.));
ENDSEC;
END-ISO-10303-21;
";
        let ex = parse(t).unwrap();
        // The records after the broken one are still read.
        assert_eq!(ex.originating_system, "sys");
        assert_eq!(ex.schemas, vec!["AUTOMOTIVE_DESIGN"]);
        assert_eq!(ex.get(1).unwrap().name(), "CARTESIAN_POINT");
        // A header with nothing after the junk to resume at is still an error.
        assert!(
            parse(
                "ISO-10303-21;
HEADER;
FILE_NAME('a');junk').;ENDSEC;DATA;ENDSEC;END-ISO-10303-21;"
            )
            .is_err()
        );
    }

    /// #11650: skipping bad header records stops at DATA when the header's `ENDSEC;` is
    /// missing, so the entities are not skipped as header records and the file is an error.
    #[test]
    fn a_header_without_endsec_does_not_swallow_the_data_section() {
        for data in ["DATA;", "DATA('d', ('AUTOMOTIVE_DESIGN'));"] {
            let t = format!(
                "ISO-10303-21;\nHEADER;\nBAD;\n{data}\n#1=A();\nENDSEC;\nEND-ISO-10303-21;\n"
            );
            let e = parse(&t).unwrap_err().to_string();
            assert!(e.contains("line 4"), "{e}");
        }
    }

    /// #11650: many bad header records in a row are skipped in time that grows with the file,
    /// and the error after them still names the right line.
    #[test]
    fn many_bad_header_records_are_skipped_in_one_pass() {
        let n = 100_000;
        let bad = "BAD;\n".repeat(n);
        let ok = format!(
            "ISO-10303-21;\nHEADER;\n{bad}ENDSEC;\nDATA;\n#1=A();\nENDSEC;\nEND-ISO-10303-21;\n"
        );
        assert_eq!(parse(&ok).unwrap().get(1).unwrap().name(), "A");
        let broken =
            format!("ISO-10303-21;\nHEADER;\n{bad}DATA;\n#1=A();\nENDSEC;\nEND-ISO-10303-21;\n");
        let e = parse(&broken).unwrap_err().to_string();
        assert!(e.contains(&format!("line {}", n + 3)), "{e}");
    }

    #[test]
    fn short_entity_names_read_as_their_long_names() {
        let ex = parse(&data(
            "#1=CRTPNT('',(0.,1.,2.));#2=PLYLP('',(#1));#3=SOME_SHRT('');#4=VRTPNT('',#1);#5=FCBND('',#2,.T.);",
        ))
        .unwrap();
        let name = |id: u64| ex.get(id).map(|e| e.name().to_string());
        assert_eq!(name(1).as_deref(), Some("CARTESIAN_POINT"));
        assert_eq!(name(2).as_deref(), Some("POLY_LOOP"));
        assert_eq!(name(4).as_deref(), Some("VERTEX_POINT"));
        assert_eq!(name(5).as_deref(), Some("FACE_BOUND"));
        // A name outside the table is kept as written.
        assert_eq!(name(3).as_deref(), Some("SOME_SHRT"));
    }

    #[test]
    fn hostile_text_is_an_error() {
        for t in [
            String::new(),
            "garbage".into(),
            "ISO-10303-21;".into(),
            "ISO-10303-21;DATA;#1=A(".into(),
            "ISO-10303-21;DATA;#1=A('x".into(),
            "ISO-10303-21;DATA;#1=A(/*".into(),
            data("#=A();"),
            data("#99999999999999999999999=A();"),
            // An exponent written with a fraction is no number: `bad number`.
            data("#1=A(1e999999.);"),
            // A number needs a digit before its exponent.
            data("#1=A(.);"),
            data("#1=A(+.);"),
            data("#1=A(-.E3);"),
            // An integer beyond i64 is refused, not read as a real.
            data("#1=A(99999999999999999999);"),
        ] {
            assert!(parse(&t).is_err(), "{t:?} parsed");
        }
        // A real beyond f64 parses as infinity, which `as_f64` refuses where it is used.
        let big = parse(&data("#1=A(1.E999999);")).unwrap();
        let p = &big.get(1).unwrap().params()[0];
        assert_eq!(*p, Param::Real(f64::INFINITY));
        assert_eq!(p.as_f64(), None);
        // A byte order mark before the header is skipped.
        assert!(parse(&format!("\u{feff}{}", data(""))).is_ok());
        let deep = format!(
            "ISO-10303-21;DATA;#1=A({}{});ENDSEC;END-ISO-10303-21;",
            "(".repeat(10_000),
            ")".repeat(10_000)
        );
        assert!(parse(&deep).is_err());
        let dup = parse("ISO-10303-21;DATA;#1=A(1);#1=B();ENDSEC;END-ISO-10303-21;").unwrap();
        assert_eq!(dup.duplicates, vec![1]);
        assert_eq!(dup.get(1).unwrap().name(), "A");
        assert_eq!(decode_string(b"\\X\\E9"), "\u{e9}");
        assert_eq!(decode_string(b"a\\X2\\00E900E8\\X0\\b"), "a\u{e9}\u{e8}b");
        assert_eq!(decode_string(b"\\"), "\\");
        // One run per character, as SolidCraft's `step_out` writes them (SolidCraft #2344).
        assert_eq!(
            decode_string(b"\\X2\\5706\\X0\\\\X2\\89D2\\X0\\20"),
            "\u{5706}\u{89d2}20"
        );
        assert_eq!(
            decode_string(b"\\X4\\0001F600\\X0\\\\X2\\00E9\\X0\\\\S\\a"),
            "\u{1f600}\u{e9}\u{e1}"
        );
        // `\S\` takes a basic-alphabet character; before a UTF-8 one it is kept as written.
        assert_eq!(decode_string("\\S\\\u{e9}".as_bytes()), "\\S\\\u{e9}");
    }

    /// The decoded text, with the windows its terminator searches compare counted: the test
    /// stops at the first one beyond the text's length, which a decoder searching the same
    /// tail again reaches.
    fn decode_counted(raw: &[u8]) -> String {
        let mut steps = 0;
        decode_string_with(raw, |rest| {
            rest.windows(4).position(|w| {
                steps += 1;
                assert!(
                    steps <= raw.len(),
                    "more search steps than {} bytes",
                    raw.len()
                );
                w == b"\\X0\\"
            })
        })
    }

    #[test]
    fn run_terminators_are_searched_once() {
        // The space keeps a tag's closing backslash from pairing with the next tag's opening one
        // as an escaped `\\`, which would leave only the first tag to search from.
        for tag in [&b"\\X2\\ "[..], b"\\X4\\ "] {
            let raw = tag.repeat(100_000);
            // No `\X0\` anywhere: every tag is kept as written.
            assert_eq!(decode_counted(&raw).as_bytes(), raw.as_slice());
        }
        let raw = b"\\X2\\00E9\\X0\\".repeat(100_000);
        assert_eq!(decode_counted(&raw), "\u{e9}".repeat(100_000));
    }

    #[test]
    fn parameters_are_counted_against_the_limit() {
        // `$`, the list, its `$`, the typed value and its `1.`: five parameters.
        let t = data("#1=A($,($),T(1.));");
        let at = |params| parse_limited(&t, None, Limits { params, ..LIMITS });
        assert!(at(5).is_ok());
        assert_eq!(at(4).unwrap_err(), Error::TooManyParams { limit: 4 });
        // The count runs over the whole file, not one entity.
        let two = data("#1=A($,$);#2=A($,$);");
        assert_eq!(
            parse_limited(
                &two,
                None,
                Limits {
                    params: 3,
                    ..LIMITS
                }
            )
            .unwrap_err(),
            Error::TooManyParams { limit: 3 }
        );
    }

    #[test]
    fn records_are_counted_against_the_limit() {
        // Empty parts of complex instances hold no parameter but each is a record.
        let t = data("#1=(A()B()C());");
        let at = |records| parse_limited(&t, None, Limits { records, ..LIMITS });
        assert!(at(3).is_ok());
        assert_eq!(at(2).unwrap_err(), Error::TooManyRecords { limit: 2 });
        // The count runs over the whole file, simple instances included.
        let two = data("#1=(A()B());#2=C();");
        assert_eq!(
            parse_limited(
                &two,
                None,
                Limits {
                    records: 2,
                    ..LIMITS
                }
            )
            .unwrap_err(),
            Error::TooManyRecords { limit: 2 }
        );
    }

    #[test]
    fn a_raised_size_limit_reads_a_longer_text_and_raises_the_counts_with_it() {
        let t = data("#1=A($);");
        let small = Limits {
            bytes: t.len() - 1,
            ..LIMITS
        };
        assert_eq!(
            parse_limited(&t, None, small).unwrap_err(),
            Error::TooLarge {
                bytes: t.len(),
                limit: t.len() - 1
            }
        );
        assert!(
            parse_limited(
                &t,
                None,
                Limits {
                    bytes: t.len(),
                    ..LIMITS
                }
            )
            .is_ok()
        );
        // The message names the limit in force, not the default (#13329).
        let e = Error::TooLarge {
            bytes: 909 << 20,
            limit: 2048 << 20,
        };
        assert_eq!(e.to_string(), "STEP file too large (909 MB, limit 2048 MB)");
        // A raised size raises every count by the same factor; a lower one changes nothing.
        assert_eq!(Limits::for_bytes(0), LIMITS);
        assert_eq!(Limits::for_bytes(MAX_BYTES), LIMITS);
        assert_eq!(
            Limits::for_bytes(4 * MAX_BYTES),
            Limits {
                bytes: 4 * MAX_BYTES,
                entities: min(4 * MAX_BYTES / BYTES_PER_RECORD, MAX_COUNT),
                records: min(4 * MAX_BYTES / BYTES_PER_RECORD, MAX_COUNT),
                params: min(4 * MAX_BYTES / BYTES_PER_PARAM, MAX_COUNT),
                memory: usize::MAX,
            }
        );
    }

    

    /// A text's counts are held to what a real file of its own length holds, so a hostile text
    /// well within the size limit can't make the parse hold more than [`PEAK_PER_BYTE`] times
    /// its size.
    #[test]
    fn a_text_s_counts_follow_its_own_length() {
        // `$,` is two bytes a parameter, half the density any real file reaches.
        let dense = data(&format!("#1=A({}$);", "$,".repeat(400)));
        assert_eq!(
            parse_limited(&dense, None, LIMITS).unwrap_err(),
            Error::TooManyParams {
                limit: dense.len() / BYTES_PER_PARAM
            }
        );
        // At a real density the same count of parameters is read.
        let real = data(&format!("#1=A({}$);", "1.5,".repeat(400)));
        assert!(parse_limited(&real, None, LIMITS).is_ok());
    }

    

    #[test]
    fn duplicate_instances_count_against_the_entity_limit() {
        let limits = Limits {
            entities: 2,
            ..LIMITS
        };
        assert!(parse_limited(&data("#1=A();#2=A();"), None, limits).is_ok());
        assert_eq!(
            parse_limited(&data("#1=A();#1=A();#1=A();"), None, limits).unwrap_err(),
            Error::TooManyEntities { limit: 2 }
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
