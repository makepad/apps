
    use super::*;

    fn read_context(uncertainties: &str) -> Context {
        let data = format!(
            "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
             #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
             #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
             #3=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());
             #20=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-04),#1,'distance','');
             #21=UNCERTAINTY_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.1),#2,'angle','');
             #22=UNCERTAINTY_MEASURE_WITH_UNIT(SOLID_ANGLE_MEASURE(0.2),#3,'solid angle','');
             #23=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(2.E-04),$,'distance','');
             #100=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT(({uncertainties}))
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#1,#2,#3))REPRESENTATION_CONTEXT('',''));
             ENDSEC;END-ISO-10303-21;"
        );
        context(&crate::p21::parse(&data).unwrap(), 100)
    }

    /// A length unit whose `SI_UNIT` names the radian (or an angle unit naming the metre) has no
    /// size [`length_mm`] can read; geometry ([`unit_factor`]) still takes it as 1 mm.
    #[test]
    fn a_unit_whose_si_base_is_not_its_kind_has_no_strict_size() {
        let ex = crate::p21::parse(
            "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
             #1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.RADIAN.));
             #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT(.MILLI.,.METRE.));
             #3=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(2.),#1);
             #4=(CONVERSION_BASED_UNIT('two',#3)LENGTH_UNIT()NAMED_UNIT(*));
             #5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));
             ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        assert_eq!(length_mm(&ex, 1), None);
        assert_eq!(length_mm(&ex, 4), None);
        assert_eq!(factor(&ex, 2, 0, true), None);
        assert_eq!(length_mm(&ex, 5), Some(10.0));
        assert_eq!(unit_factor(&ex, 1), Some((UnitKind::Length, 1.0)));
        assert_eq!(unit_factor(&ex, 4), Some((UnitKind::Length, 2.0)));
    }

    /// An inch whose conversion factor is a complex instance listing an empty
    /// `LENGTH_MEASURE_WITH_UNIT()` before the `MEASURE_WITH_UNIT` that holds 25.4 of a millimetre
    /// (#25169). A density reads the factor from its measure record: 25.4 x (milli x 1000 mm) =
    /// 25.4 mm. Geometry reads the first record, which has no value, so the unit has no size and
    /// the context keeps its 1 mm per unit, as before this reader read densities: changing that
    /// would change the size of designs that already hold such an import.
    #[test]
    fn a_complex_inch_factor_is_read_for_a_density_and_not_for_geometry() {
        let ex = crate::p21::parse(
            "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
             #5=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
             #6=(LENGTH_MEASURE_WITH_UNIT()MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#5));
             #7=(CONVERSION_BASED_UNIT('INCH',#6)LENGTH_UNIT()NAMED_UNIT(#8));
             #8=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);
             #9=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#7))
             REPRESENTATION_CONTEXT('',''));
             ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        assert_eq!(length_mm(&ex, 7), Some(25.4));
        assert_eq!(factor(&ex, 7, 0, true), Some((UnitKind::Length, 25.4)));
        assert_eq!(unit_factor(&ex, 7), None);
        assert_eq!(context(&ex, 9).units.len, 1.0);
    }

    #[test]
    fn only_applicable_uncertainties_set_distance_tolerance() {
        assert_eq!(read_context("#20,#21,#22").uncertainty, Some(1e-4));
        assert_eq!(read_context("#21,#22").uncertainty, None);
        assert_eq!(read_context("#21,#20").uncertainty, Some(1e-4));
        assert_eq!(read_context("#20,#23,#22").uncertainty, Some(2e-4));
    }

    /// A context and its unit written with Part 21 short names (#36579) read as the long ones: a
    /// file in metres is read in metres, with no note that it names no length unit.
    #[test]
    fn a_length_unit_written_with_short_names_is_read() {
        let ex = crate::p21::parse(
            "ISO-10303-21;HEADER;FILE_SCHEMA(('CONFIG_CONTROL_DESIGN'));ENDSEC;DATA;
             #1=(LNGUNT()NMDUNT(*)SUNT($,.METRE.));
             #9=(GMRPCN(3)GUAC((#1))RPRCNT('',''));
             ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        assert_eq!(context(&ex, 9).units.len, 1000.0);
        assert_eq!(length_unit_note(&ex, 9), None);
    }

    /// A context says when its angle unit is missing or cannot be sized; radians and degrees say
    /// nothing.
    #[test]
    fn an_angle_unit_the_file_leaves_unreadable_is_noted() {
        let note = |unit: &str| {
            let ex = crate::p21::parse(&format!(
                "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
                 #1={unit};
                 #2=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));
                 #3=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.0174532925),#2);
                 #9=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1))REPRESENTATION_CONTEXT('',''));
                 ENDSEC;END-ISO-10303-21;"
            ))
            .unwrap();
            angle_unit_note(&ex, 9)
        };
        assert_eq!(note("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))"), None);
        assert_eq!(note("(CONVERSION_BASED_UNIT('DEGREE',#3)NAMED_UNIT(*)PLANE_ANGLE_UNIT())"), None);
        let none = note("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))").unwrap();
        assert!(none.contains("names no plane angle unit") && none.ends_with("read as radians"), "{none}");
        let unsized_unit = note("(CONTEXT_DEPENDENT_UNIT('DEGREE')NAMED_UNIT(*)PLANE_ANGLE_UNIT())").unwrap();
        assert!(unsized_unit.contains("plane angle unit #1") && unsized_unit.ends_with("read as radians"), "{unsized_unit}");
    }

    /// Angles are read for a cone and for a circle that is not an edge's and is trimmed by two
    /// parameters, preferred or not; not for a plane, a circle with a trim that is a point only,
    /// the bounds of a trimmed cylinder, or a mapped item's representation.
    #[test]
    fn only_angle_entities_read_an_angle() {
        let ex = crate::p21::parse(
            "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
             #1=CONICAL_SURFACE('',$,1.,0.5);
             #2=ADVANCED_FACE('',(),#1,.T.);
             #3=PLANE('',$);
             #4=CIRCLE('',$,1.);
             #5=TRIMMED_CURVE('',#4,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);
             #6=TRIMMED_CURVE('',#4,(#8,PARAMETER_VALUE(0.)),(#8,PARAMETER_VALUE(1.)),.T.,.CARTESIAN.);
             #7=MAPPED_ITEM('',#2,#3);
             #8=CARTESIAN_POINT('',(1.,0.,0.));
             #9=TRIMMED_CURVE('',#4,(#8),(PARAMETER_VALUE(1.)),.T.,.CARTESIAN.);
             #10=CYLINDRICAL_SURFACE('',$,1.);
             #11=RECTANGULAR_TRIMMED_SURFACE('',#10,0.,1.,0.,1.,.T.,.T.);
             #12=RECTANGULAR_TRIMMED_SURFACE('',#1,0.,1.,0.,1.,.T.,.T.);
             ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        let reads = |item: u64| reads_angle(&ex, &[item], &mut HashSet::new());
        assert!(reads(2));
        assert!(reads(5));
        assert!(!reads(3));
        assert!(reads(6));
        assert!(!reads(7));
        assert!(!reads(9));
        assert!(!reads(11));
        assert!(reads(12));
    }

    /// An edge is read on its 3D curve: neither the trims around it nor its pcurves, listed by
    /// the surface curve or by a SEAM_EDGE, read an angle.
    #[test]
    fn an_edge_reads_no_angle_from_its_trims_or_pcurves() {
        let ex = crate::p21::parse(
            "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
             #1=CIRCLE('',$,1.);
             #2=TRIMMED_CURVE('',#1,(PARAMETER_VALUE(0.)),(PARAMETER_VALUE(1.)),.T.,.PARAMETER.);
             #3=DEFINITIONAL_REPRESENTATION('',(#2),$);
             #4=PCURVE('',$,#3);
             #5=SURFACE_CURVE('',#2,(#4),.CURVE_3D.);
             #6=EDGE_CURVE('',$,$,#5,.T.);
             #7=SEAM_EDGE('',*,*,#6,.T.,#4);
             #8=SEAM_CURVE('',#2,(#4,#4),.CURVE_3D.);
             #9=EDGE_CURVE('',$,$,#8,.T.);
             #10=INTERSECTION_CURVE('',#2,(#4,#4),.CURVE_3D.);
             #11=EDGE_CURVE('',$,$,#10,.T.);
             ENDSEC;END-ISO-10303-21;",
        )
        .unwrap();
        let reads = |item: u64| reads_angle(&ex, &[item], &mut HashSet::new());
        assert!(reads(2));
        for item in [6, 7, 9, 11] {
            assert!(!reads(item), "#{item}");
        }
    }

    /// A context whose length unit is missing or cannot be sized says what its lengths are read
    /// as; one that names a readable unit says nothing.
    #[test]
    fn a_length_unit_the_file_leaves_unreadable_is_noted() {
        let note = |unit: &str| {
            let ex = crate::p21::parse(&format!(
                "ISO-10303-21;HEADER;FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));ENDSEC;DATA;
                 #1={unit};
                 #9=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#1))REPRESENTATION_CONTEXT('',''));
                 ENDSEC;END-ISO-10303-21;"
            ))
            .unwrap();
            length_unit_note(&ex, 9)
        };
        assert_eq!(note("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))"), None);
        assert_eq!(note("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.))"), None);
        let prefix = note("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.WIBBLE.,.METRE.))").unwrap();
        assert!(prefix.contains(".WIBBLE.") && prefix.contains("1000 mm per unit"), "{prefix}");
        let radian = note("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.RADIAN.))").unwrap();
        assert!(radian.contains("length unit #1") && radian.contains("1 mm per unit"), "{radian}");
        let none = note("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))").unwrap();
        assert!(none.contains("names no length unit") && none.contains("1 mm per unit"), "{none}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
