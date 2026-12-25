
    use super::*;

    fn of(schemas: &[&str]) -> Declared {
        declared(&schemas.iter().map(ToString::to_string).collect::<Vec<_>>())
    }

    fn ap242(id: &str) -> String {
        format!("AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF {{ {id} }}")
    }

    #[test]
    fn ap242_editions_by_identifier() {
        for (id, edition) in [
            ("1 0 10303 442 1 1 4", Ap242Edition::First),
            ("1 0 10303 442 3 1 4", Ap242Edition::Second),
            ("1 0 10303 442 4 1 4", Ap242Edition::Third),
            ("1 0 10303 442 7 1 4", Ap242Edition::Fourth),
            ("1 0 10303 442 5 1 4", Ap242Edition::Fourth),
        ] {
            let d = of(&[&ap242(id)]);
            assert_eq!(d, known(Protocol::Ap242(Some(edition))), "{id}");
        }
        assert_eq!(
            Protocol::Ap242(Some(Ap242Edition::Fourth)).to_string(),
            "AP242 edition 4"
        );
    }

    /// What a written file declares, spelled out: the identifiers from MBx-IF's table of EXPRESS
    /// schemas and the years of ISO 10303-242:2014, :2020, :2022 and :2025. Each reads back as
    /// its own edition.
    #[test]
    fn each_edition_is_declared_by_its_identifier_and_year() {
        for (edition, id, year) in [
            (Ap242Edition::First, "1 0 10303 442 1 1 4", 2014),
            (Ap242Edition::Second, "1 0 10303 442 3 1 4", 2020),
            (Ap242Edition::Third, "1 0 10303 442 4 1 4", 2022),
            (Ap242Edition::Fourth, "1 0 10303 442 7 1 4", 2025),
        ] {
            assert_eq!((edition.schema(), edition.year()), (ap242(id), year));
            assert_eq!(
                of(&[&edition.schema()]),
                known(Protocol::Ap242(Some(edition)))
            );
        }
        assert_eq!(Ap242Edition::default(), Ap242Edition::First);
    }

    #[test]
    fn ap203_and_ap214_by_name() {
        for name in AP203 {
            assert_eq!(of(&[name]), known(Protocol::Ap203), "{name}");
            let with_id = format!("{name} {{ 1 0 10303 403 2 1 2 }}");
            assert_eq!(of(&[&with_id]), known(Protocol::Ap203), "{with_id}");
        }
        for name in AP214 {
            assert_eq!(of(&[name]), known(Protocol::Ap214), "{name}");
            let with_id = format!("{name} {{ 1 0 10303 214 1 1 1 1 }}");
            assert_eq!(of(&[&with_id]), known(Protocol::Ap214), "{with_id}");
        }
    }

    #[test]
    fn names_ignore_case_and_spaces() {
        let third = known(Protocol::Ap242(Some(Ap242Edition::Third)));
        for schema in [
            "ap242_managed_model_based_3d_engineering_mim_lf { 1 0 10303 442 4 1 4 }",
            "Ap242_Managed_Model_Based_3D_Engineering_Mim_Lf{1 0 10303 442 4 1 4}",
            "  AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF   {   1  0 10303\t442 4 1 4   }  ",
        ] {
            assert_eq!(of(&[schema]), third, "{schema:?}");
        }
        assert_eq!(of(&["  automotive_design  "]), known(Protocol::Ap214));
        assert_eq!(of(&["Config_Control_Design"]), known(Protocol::Ap203));
    }

    #[test]
    fn ap242_without_identifier_is_read_with_a_warning() {
        let d = of(&["AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF"]);
        assert_eq!(d.protocol, Protocol::Ap242(None));
        assert!(d.warning.is_some_and(|w| w.contains("without its edition")));
    }

    #[test]
    fn unknown_identifier_is_read_with_a_warning() {
        for schema in [
            ap242("1 0 10303 442 9 1 4"),
            ap242("1 0 10303 442 1 1"),
            ap242("1 0 10303 442 x 1 4"),
            ap242("1 0 10303 442 99999999999 1 4"),
            ap242(""),
            "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4".into(),
        ] {
            let d = of(&[&schema]);
            assert_eq!(d.protocol, Protocol::Ap242(None), "{schema}");
            assert!(
                d.warning.is_some_and(|w| w.contains("names no edition")),
                "{schema}"
            );
        }
    }

    #[test]
    fn unknown_or_missing_schema_is_read_with_a_warning() {
        for (schemas, says) in [
            (&[][..], "declares no schema"),
            (&[""][..], "declares no schema"),
            (&["X_DESIGN"][..], "X_DESIGN is not AP203"),
        ] {
            let d = of(schemas);
            assert_eq!(d.protocol, Protocol::Unknown, "{schemas:?}");
            assert!(d.warning.is_some_and(|w| w.contains(says)), "{schemas:?}");
        }
    }

    #[test]
    fn the_first_known_schema_decides() {
        assert_eq!(of(&["X", "AUTOMOTIVE_DESIGN"]), known(Protocol::Ap214));
        let both = [
            "AUTOMOTIVE_DESIGN".to_string(),
            ap242("1 0 10303 442 4 1 4"),
        ];
        assert_eq!(declared(&both), known(Protocol::Ap214));
        // A name past the first MAX_SCHEMAS is not looked at.
        let mut late = vec!["X".to_string(); MAX_SCHEMAS];
        late.push("AUTOMOTIVE_DESIGN".into());
        assert_eq!(declared(&late).protocol, Protocol::Unknown);
    }

    /// A small generator for the hostile shapes (no dependency).
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % n.max(1)
        }
    }

    #[test]
    fn hostile_names_never_panic() {
        let names = [
            AP242,
            "ap242_managed_model_based_3d_engineering_mim_lf",
            "AUTOMOTIVE_DESIGN",
            "",
            " ",
            "{",
            "}",
            "}{",
            "{{}}",
            "é漢字🙂",
        ];
        let many_arcs = "1 ".repeat(10_000);
        let ids = [
            "1 0 10303 442 4 1 4",
            "1 0 10303 442 7 1 4",
            "",
            "{",
            "}",
            "999999999999999999999999999999",
            many_arcs.as_str(),
            "1 0 10303 442 4 1 4 }{ 1",
            "é漢字🙂 1 0",
            "-1 0 10303 442 4 1 4",
        ];
        let long_name = "é".repeat(10_000);
        let mut rng = Lcg(13736);
        let longest = MAX_SHOWN + 200;
        for _ in 0..10_000 {
            let count = rng.below(MAX_SCHEMAS + 4);
            let mut schemas = Vec::new();
            for _ in 0..count {
                let name = match rng.below(12) {
                    10 => long_name.as_str(),
                    11 => many_arcs.as_str(),
                    i => names.get(i).copied().unwrap_or(""),
                };
                let schema = match rng.below(3) {
                    0 => name.to_string(),
                    1 => format!("{name} {{ {} }}", ids[rng.below(ids.len())]),
                    _ => format!("{name}{{{}", ids[rng.below(ids.len())]),
                };
                schemas.push(schema);
            }
            let d = declared(&schemas);
            if let Some(w) = &d.warning {
                assert!(
                    w.chars().count() <= longest,
                    "{} characters",
                    w.chars().count()
                );
            }
            // The first schema decides when it is AP242 with a known identifier.
            if let Some(first) = schemas.first()
                && let (name, Some((id, true))) = split(first)
                && name.eq_ignore_ascii_case(AP242)
                && let Some(edition) = edition(id)
            {
                assert_eq!(d, known(Protocol::Ap242(Some(edition))), "{first:?}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
