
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

    #[test]
    fn only_applicable_uncertainties_set_distance_tolerance() {
        assert_eq!(read_context("#20,#21,#22").uncertainty, Some(1e-4));
        assert_eq!(read_context("#21,#22").uncertainty, None);
        assert_eq!(read_context("#21,#20").uncertainty, Some(1e-4));
        assert_eq!(read_context("#20,#23,#22").uncertainty, Some(2e-4));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
