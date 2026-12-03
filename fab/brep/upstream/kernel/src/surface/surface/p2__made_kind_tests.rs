
    use super::*;
    use crate::math::{Point3, Vec3};
    use crate::surface::torus::TorusOptions;

    /// A torus without NURB (the constructor makes none), inside out so that the made
    /// kind must keep the flag the copy constructor resets.
    fn lazy_torus(k: &Kernel) -> Surface {
        let mut t = Torus::new(
            k,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent2d::from_bounds(0.0, 0.0, 270.0, 180.0),
            5.0,
            1.0,
            TorusOptions {
                swap_uv: false,
                inside_out: false,
                circle_nurb: None,
            },
        )
        .unwrap();
        t.inside_out = true;
        Surface::from(t)
    }

    fn torus_of(s: &Surface) -> &Torus {
        let SurfaceKind::Torus(t) = s.kind() else {
            panic!("a torus");
        };
        t
    }

    #[test]
    fn a_const_query_keeps_the_made_kind_on_the_surface() {
        let k = Kernel::default();
        let s = lazy_torus(&k);
        assert!(torus_of(&s).base().base().gw_nurb().is_none());
        let eval_copy = s.clone_for_evaluation().unwrap();

        // GetNaturalUVDomain makes the NURB (GetOrCreateGwNurbPointer) and keeps it
        let domain = s.natural_uv_domain_with_nurb(&k).unwrap();
        assert!(s.has_made_nurb());
        let made = torus_of(&s);
        assert!(
            made.base().base().gw_nurb().is_some(),
            "kind() sees the NURB"
        );
        assert!(
            made.base().have_polar_conversion(),
            "and the rebuilt converter"
        );
        assert!(made.inside_out, "the made kind is an exact copy");
        assert_eq!(s.natural_uv_domain_if_built(), domain);

        // the made object is the one an in-place MakeNurb gives
        let mut in_place = lazy_torus(&k);
        let SurfaceKind::Torus(t) = in_place.kind_mut() else {
            panic!("a torus");
        };
        t.make_nurb(&k).unwrap();
        assert!(
            s.approx_eq(&k, &in_place).unwrap(),
            "operator== sees the NURB"
        );
        assert_eq!(in_place.natural_uv_domain_if_built(), domain);

        // the evaluation copy taken before stands for the same object
        assert!(eval_copy.shares_made_kind_with(&s));
        assert!(torus_of(&eval_copy).base().base().gw_nurb().is_some());

        // the copy constructor copies the made object
        let copy = s.clone();
        assert!(!copy.shares_made_kind_with(&s));
        assert!(torus_of(&copy).base().base().gw_nurb().is_some());
    }

    #[test]
    fn an_edit_detaches_the_made_kind_from_evaluation_copies() {
        let k = Kernel::default();
        let s = lazy_torus(&k);
        let mut edited = s.clone_for_evaluation().unwrap();
        s.kind_with_nurb(&k).unwrap();
        assert!(edited.shares_made_kind_with(&s));

        // the edit applies to the made object (it keeps its NURB) on a cell of its own
        let SurfaceKind::Torus(t) = edited.kind_mut() else {
            panic!("a torus");
        };
        assert!(t.base().base().gw_nurb().is_some());
        t.inside_out = false;
        assert!(!edited.shares_made_kind_with(&s));
        assert!(!edited.has_made_nurb());
        assert!(torus_of(&s).inside_out, "the original is untouched");
        assert!(s.has_made_nurb());
    }

    #[test]
    fn copy_makes_the_source_nurb_first() {
        let k = Kernel::default();
        let s = lazy_torus(&k);
        let copy = s.copy(&k).unwrap();
        assert!(s.has_made_nurb(), "the source keeps the NURB the copy made");
        assert!(torus_of(&copy).base().base().gw_nurb().is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
