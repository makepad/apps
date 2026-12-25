

    #[test]
    fn a_lean_is_within_tolerance_by_how_far_it_moves_the_far_end_of_its_reach() {
        let tol = 1.0e-5;
        // a wall 1000 tall leaning 0.3 degrees: its top stands 5.24 off upright, far out
        let s = det::sin(0.3_f64.to_radians());
        assert!(1000.0 * s > 5.2);
        assert!(!leans_within(s, 1000.0, tol));
        // the same lateral miss (just under tol) over a short wall, and over the tall one
        let lateral = 0.9 * tol;
        assert!(leans_within(lateral / 10.0, 10.0, tol));
        assert!(leans_within(lateral / 1000.0, 1000.0, tol));
        assert!(!leans_within(2.0 * tol / 1000.0, 1000.0, tol));
        // the old half-degree window held the 0.3 degree lean on any reach
        assert!(s <= det::sin(0.5_f64.to_radians()));
        // degenerate reaches
        assert_eq!(lean_sine(0.0, tol), 1.0);
        assert_eq!(lean_sine(f64::NAN, tol), 0.0);
        assert_eq!(lean_sine(f64::INFINITY, tol), 0.0);
        assert!(leans_within(-0.5 * tol, 1.0, tol));
    }
    use super::*;

    // ---- the SmBrep overloads ----------------------------------------------------------

    #[test]
    fn brep_zone_tolerances_are_the_brep_tolerance_as_a_zone_tolerance() {
        let k = Kernel::default();
        let mut b = Brep::new();
        assert_eq!(
            brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize),
            ZONE_TOL_3D
        );
        // SmZoneTol3d(double): fabs, and SM_USE_DEFAULT is the system zone tolerance
        b.set_tolerance(-2e-4);
        for small in [SmallTopoType::NormalSize, SmallTopoType::SmallSize] {
            assert_eq!(brep_zone_tol_3d(&k, &b, small), 2e-4);
            assert_eq!(brep_approx_tol_3d(&k, &b, small), 1e-4);
            assert_eq!(brep_xsect_tol_3d(&k, &b, small), 4e-4);
        }
        assert_eq!(brep_calc_face_zone_tol_3d(&k, &b), 2e-4);
        b.set_tolerance(USE_DEFAULT);
        assert_eq!(
            brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize),
            k.tolerances.zone_tol_3d
        );
        b.set_tolerance(UNINIT_TOL);
        assert_eq!(
            brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize),
            UNINIT_TOL
        );
    }

    #[test]
    fn brep_model_size_estimate_and_ratio_chase_the_context() {
        let mut k = Kernel::default();
        let mut b = Brep::new();
        let other = Brep::new();
        assert_eq!(brep_model_size_estimate(&k, &b), MODEL_SIZE_ESTIMATE);
        assert_eq!(brep_large_small_size_ratio(&k, &b), LARGE_SMALL_SIZE_RATIO);
        assert_eq!(brep_size_zone_tol_3d(&k, &b), 1e-5);
        // 500..50000 -> 1e-4, on this B-rep alone: the context and another B-rep
        // keep the default
        assert_eq!(set_brep_model_size_estimate(&mut b, 5000.0), 1e-4);
        assert_eq!(brep_model_size_estimate(&k, &b), 5000.0);
        assert_eq!(
            context_model_size_estimate(&k, &k.context),
            MODEL_SIZE_ESTIMATE
        );
        assert_eq!(k.context.this_zone_tol_3d(), 1e-5);
        assert_eq!(brep_model_size_estimate(&k, &other), MODEL_SIZE_ESTIMATE);
        assert_eq!(brep_zone_tol_3d(&k, &b, SmallTopoType::NormalSize), 1e-4);
        assert_eq!(brep_size_zone_tol_3d(&k, &b), 1e-4);
        assert_eq!(brep_size_zone_tol_3d(&k, &other), 1e-5);
        assert_eq!(brep_size_calc_gap_zone_tol_3d(&k, 0.0, 0.0, &b, None), 1e-4);
        set_brep_large_small_size_ratio(&mut b, 10.0);
        assert_eq!(brep_large_small_size_ratio(&k, &b), 10.0);
        assert_eq!(k.context.stored_large_small_size_ratio(), USE_DEFAULT);
        assert_eq!(
            brep_large_small_size_ratio(&k, &other),
            LARGE_SMALL_SIZE_RATIO
        );
        // what the caller configures on the context is every defaulting B-rep's
        set_context_model_size_estimate(&mut k.context, 0.05);
        k.context.set_this_large_small_size_ratio(3.0);
        assert_eq!(brep_model_size_estimate(&k, &other), 0.05);
        assert_eq!(brep_size_zone_tol_3d(&k, &other), 1e-6);
        assert_eq!(brep_large_small_size_ratio(&k, &other), 3.0);
        assert_eq!(brep_model_size_estimate(&k, &b), 5000.0);
        assert_eq!(brep_size_zone_tol_3d(&k, &b), 1e-4);
        assert_eq!(brep_large_small_size_ratio(&k, &b), 10.0);
    }

    #[test]
    fn brep_gap_zone_tolerances_default_to_the_brep_tolerance() {
        let k = Kernel::default();
        let mut b = Brep::new();
        b.set_tolerance(1e-3);
        let gain = gap_gain(&k);
        // the default dominates small gaps
        assert_eq!(brep_calc_edge_zone_tol_3d(&k, 1e-6, 1e-6, &b, None), 1e-3);
        assert_eq!(brep_calc_vertex_zone_tol_3d(&k, 1e-6, 1e-6, &b, None), 1e-3);
        // half the gain-scaled 1D gap, the 2D gap less the default, the optional max
        assert_eq!(
            brep_calc_edge_zone_tol_3d(&k, 0.1, 0.0, &b, None),
            gain * 0.1 / 2.0
        );
        assert_eq!(
            brep_calc_vertex_zone_tol_3d(&k, 0.0, 0.1, &b, None),
            gain * 0.1 - 1e-3
        );
        assert_eq!(brep_calc_edge_zone_tol_3d(&k, 0.0, 0.0, &b, Some(0.5)), 0.5);
        assert_eq!(
            brep_calc_vertex_zone_tol_3d(&k, 0.0, 0.0, &b, Some(0.5)),
            0.5
        );
        // not the context's tolerance
        assert_ne!(
            brep_calc_edge_zone_tol_3d(&k, 0.0, 0.0, &b, None),
            calc_edge_zone_tol_3d(&k, 0.0, 0.0, None, Some(&k.context))
        );
    }

    #[test]
    fn brep_scaled_zero_is_that_of_its_bounding_box() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(
            &mut k,
            Vec3::new(-3.0, 1.0, 2.0),
            1000.0,
            1.0,
            1.0,
        )
        .unwrap();
        let bbox = crate::query::brep::calculate_bounding_box(
            &k,
            &b,
            crate::query::brep::BoundingBoxOptions::default(),
        )
        .unwrap();
        let sz = scaled_zero_of_brep(&k, &b).unwrap();
        assert_eq!(sz, bbox.scaled_zero());
        // SM_EFF_ZERO * (1 + the far corner x = 997, expanded by the entity tolerances)
        assert!((sz - EFF_ZERO * 998.0).abs() <= 1e-7 * sz, "{sz:e}");
    }

    #[test]
    fn relation_removal_preserves_other_pairs_and_releases_empty_keys() {
        let mut relation = Relation::default();
        for (first, second) in [(0, 10), (0, 11), (1, 10), (2, 12)] {
            relation.relate_pair(first, second).unwrap();
        }
        assert_eq!(relation.firsts(10), vec![0, 1]);
        relation.remove_pair(0, 10).unwrap();
        assert_eq!(relation.seconds(0), vec![11]);
        assert_eq!(relation.firsts(10), vec![1]);
        // Both keys exist, but are not paired: native RemovePair succeeds.
        relation.remove_pair(0, 12).unwrap();
        assert_eq!(relation.seconds(0), vec![11]);
        assert_eq!(relation.firsts(12), vec![2]);
        assert!(relation.remove_pair(9, 10).is_err());
        assert!(relation.remove_pair(0, 19).is_err());
        relation.remove_pair(1, 10).unwrap();
        assert!(!relation.all_firsts().contains(&1));
        assert!(!relation.all_seconds().contains(&10));
        assert!(relation.firsts(10).is_empty());
        relation.relate_pair(1, 10).unwrap();
        assert_eq!(relation.second(1), Some(10));
    }

    fn test_line(len: f64) -> Curve {
        use crate::curve::line::{BoundedLineOptions, Line};
        Curve::from(Line::bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(len, 0.0, 0.0),
            &Extent1d::from_min_max(0.0, 1.0),
            &BoundedLineOptions::default(),
        ))
    }

    #[test]
    fn curve_tolerances() {
        let k = Kernel::default();
        let c = test_line(4.0);
        // the tolerance over the speed of the curve at the parameter
        let speed = c.evaluate(&k, 0.5, 1, true, true).unwrap()[1].length();
        assert!(speed > scaled_zero());
        let t = map_to_1d_on_curve(&k, 1.0e-3, 0.5, &c).unwrap();
        assert_eq!(t, 1.0e-3 / speed);
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        assert_eq!(is_degenerate_curve(&k, None, &ivl, None), Ok(true));
        assert_eq!(is_degenerate_curve(&k, Some(&c), &ivl, None), Ok(false));
        assert_eq!(
            is_degenerate_curve(&k, Some(&c), &ivl, Some(10.0)),
            Ok(true)
        );
    }

    #[test]
    fn scaled_zero_of_unbounded_volume() {
        use crate::geom::transform::Transform;
        use crate::surface::volume::VolumeKind;
        let v = Volume::new(VolumeKind::Transform(Transform::IDENTITY));
        assert_eq!(
            scaled_zero_of_volume(&Kernel::default(), &v),
            Ok(100.0 * EFF_ZERO)
        );
        // the base class's zero natural domain is bounded: the scaled zero of its
        // (sampled) bounding box
        let t = Volume::new(VolumeKind::Base);
        let z = scaled_zero_of_volume(&Kernel::default(), &t).unwrap();
        assert!(z.is_finite() && z > 0.0, "{z}");
    }
    use crate::kernel::KernelOptions;

    fn kernel(model: f64, ratio: f64) -> Kernel {
        let model = if model == USE_DEFAULT {
            MODEL_SIZE_ESTIMATE
        } else {
            model
        };
        let zone = size_estimate_to_zone_tol_3d(model);
        let mut o = KernelOptions::default();
        o.tolerances.model_size_estimate = model;
        o.tolerances.zone_tol_3d = zone;
        o.tolerances.xsect_tol_3d = zone * 2.0;
        o.tolerances.approx_tol_3d = zone / 2.0;
        o.tolerances.large_small_size_ratio = ratio;
        Kernel::new(&o)
    }

    #[test]
    fn size_estimate_table() {
        // SmTol.cpp sm_TemplateTrial.
        assert_eq!(size_estimate_to_zone_tol_3d(50.0), 1.0e-5);
        assert_eq!(size_estimate_to_zone_tol_3d(50000.0), 1.0e-4);
        assert_eq!(size_estimate_to_zone_tol_3d(0.005), 1.0e-6);
        assert_eq!(size_estimate_to_zone_tol_3d(USE_DEFAULT), 1.0e-5);
        assert_eq!(size_estimate_to_zone_tol_3d(1.0e8), 1.0e-1);
        assert_eq!(size_estimate_to_zone_tol_3d(0.0), 0.0);
    }

    #[test]
    fn system_tolerances() {
        let k = Kernel::default();
        assert_eq!(zone_tol_3d(&k, SmallTopoType::NormalSize), 1.0e-5);
        assert_eq!(xsect_tol_3d(&k, SmallTopoType::NormalSize), 2.0e-5);
        assert_eq!(approx_tol_3d(&k, SmallTopoType::NormalSize), 5.0e-6);
        assert_eq!(zone_tol_3d(&k, SmallTopoType::SmallSize), 1000.0 * 1.0e-5);
        assert_eq!(
            context_zone_tol_3d(&k, None, SmallTopoType::ForceSmallSize),
            1.0e-5
        );
        assert_eq!(gap_gain(&k), 1.1);
        assert_eq!(model_size_estimate(&k), 50.0);
        let k = kernel(50000.0, -2.0);
        assert_eq!(zone_tol_3d(&k, SmallTopoType::ForceSmallSize), 2.0e-4);
    }

    /// T-5008: a vertex tolerance raised over its 3D gap passes the body check's half
    /// tolerance with the check's own measure of the gap, which came out `8.8e-16` larger at
    /// coordinates of 143 (vertex 721 of its 0.2 mm shell): twice the gap failed by that.
    #[test]
    fn a_covered_vertex_gap_passes_a_check_that_measures_it_again() {
        let gap = 8.48852828326681e-6;
        let at = Vec3::new(5.9986, -143.0298, 4.0);
        let remeasured = gap + 8.8e-16;
        assert!(
            remeasured > (2.0 * gap) / 2.0,
            "twice the gap fails the re-measure"
        );
        let cover = vertex_tol_covering_gap(gap, at);
        assert!(cover / 2.0 >= remeasured, "{cover:e}");
        // the pad is GAP_REMEASURE_ULPS units in the last place of 143.0298, exactly
        let ulp = crate::geom::certified::next_up(143.0298) - 143.0298;
        assert_eq!(cover, 2.0 * (gap + GAP_REMEASURE_ULPS * ulp));
        // and it is a rounding-sized pad: under 1e-5 of the gap
        assert!(cover / 2.0 - gap < 1e-5 * gap, "{cover:e}");
        // a point that is not finite pads nothing
        assert_eq!(
            vertex_tol_covering_gap(gap, Vec3::new(f64::NAN, 0.0, 0.0)),
            2.0 * gap
        );
    }

    #[test]
    fn tol_constructors() {
        let k = Kernel::default();
        assert_eq!(tol3d(-0.5), 0.5);
        assert_eq!(zone_tol3d(&k, USE_DEFAULT), 1.0e-5);
        assert_eq!(xsect_tol3d(&k, USE_DEFAULT), 2.0e-5);
        assert_eq!(approx_tol3d(&k, USE_DEFAULT), 5.0e-6);
        assert_eq!(zone_tol3d(&k, -3.0), 3.0);
        assert_eq!(tol_mul(tol3d(-2.0), -3.0), -6.0);
    }

    #[test]
    fn gap_zone_tolerances() {
        let k = Kernel::default();
        assert_eq!(calc_edge_zone_tol_3d(&k, 0.0, 0.0, None, None), 1.0e-5);
        assert_eq!(calc_edge_zone_tol_3d(&k, 2.0, 0.0, None, None), 1.1);
        assert_eq!(
            calc_vertex_zone_tol_3d(&k, 0.0, 0.0, Some(0.25), None),
            0.25
        );
        assert_eq!(calc_face_zone_tol_3d(&k, None), 1.0e-5);
    }

    #[test]
    fn in_tol_and_predicates() {
        // SmTol.cpp sm_TemplateTrial: InTol(.001, .004) etc.
        assert!(in_tol(0.001, 0.004));
        assert!(in_tol(-0.001, 0.004));
        assert!(!in_tol(0.008, 0.004));
        assert!(is_zero_speed(1e-13, 0.0, None));
        assert!(!is_zero_speed(1e-11, 0.0, None));
        assert!(is_zero_speed(0.5, 0.0, Some(1.0)));
        let k = Kernel::default();
        assert!(is_degenerate_vec3(&k, Vec3::new(1e-6, 0.0, 0.0), None));
        assert!(!is_degenerate_vec3(&k, Vec3::new(1e-4, 0.0, 0.0), None));
        assert!(are_parallel(Vec3::X, -Vec3::X, None));
        assert!(!are_parallel(Vec3::X, Vec3::Y, None));
        assert!(are_perpendicular(Vec3::X, Vec3::Y, Some(0.1)));
        assert!(!are_perpendicular(Vec3::X, Vec3::ZERO, Some(0.1)));
    }

    #[test]
    fn scaled_zeros() {
        // SmTol.cpp sm_TemplateTrial values.
        let v2 = Vec2::new(1.0, -80.0);
        let v3 = Vec3::new(16.0, 100.0, 1000.0);
        let e3 = Extent3d::from_bounds(0.0, -30.0, -600.0, 2000.0, 100.0, 10000.0);
        assert_eq!(v2.scaled_zero(), EFF_ZERO * 81.0);
        assert_eq!(v3.scaled_zero(), EFF_ZERO * 1001.0);
        assert_eq!(e3.scaled_zero(), EFF_ZERO * 10001.0);
        assert_eq!(scaled_zero2(&v2, &v3), EFF_ZERO * 1001.0);
        assert_eq!(scaled_zero3(&v2, &v3, &e3), EFF_ZERO * 10001.0);
        assert_eq!(scaled_zero4(&1.0, &v2, &v3, &e3), EFF_ZERO * 10001.0);
        let z = 7.0f64.scaled_zero();
        assert_eq!(scaled_zero_sq_of(&7.0), z * z);
        assert_eq!(scaled_zero_sqrt_of(&7.0), z.sqrt());
        assert_eq!(scaled_zero(), EFF_ZERO);
        assert_eq!(scaled_zero_sq(), EFF_ZERO_SQ);
        assert_eq!(scaled_zero_sqrt(), EFF_ZERO_SQRT);
        assert_eq!(eff_zero_param(), EFF_ZERO_PARAM);
        assert_eq!(eff_zero_ang_rad(), EFF_ZERO_RAD);
        assert_eq!(eff_zero(), EFF_ZERO);
        assert_eq!(eff_zero_sq(), EFF_ZERO_SQ);
    }

    #[test]
    fn relation_cardinalities() {
        let mut r: Relation<u32, u32> = Relation::new(Cardinality::ManyToMany);
        assert!(r.relate_to_many(1, &[5, 3, 4]).is_ok());
        assert!(r.relate_pair(2, 3).is_ok());
        assert!(r.relate_pair(2, 3).is_ok());
        assert_eq!(r.seconds(1), vec![3, 4, 5]);
        assert_eq!(r.second(1), None);
        assert_eq!(r.second(2), Some(3));
        assert_eq!(r.second(9), None);
        assert_eq!(r.all_firsts(), vec![1, 2]);
        assert_eq!(r.all_seconds(), vec![3, 4, 5]);
        r.remove_all();
        assert!(r.all_firsts().is_empty());

        let mut r: Relation<u32, u32> = Relation::new(Cardinality::OneToOne);
        assert!(r.relate_pair(1, 1).is_ok());
        assert!(r.relate_pair(1, 2).is_err());
        assert!(r.relate_pair(2, 1).is_err());
        assert!(r.relate_pair(1, 1).is_err());

        let mut r: Relation<u32, u32> = Relation::new(Cardinality::OneToMany);
        assert!(r.relate_to_many(1, &[1, 2]).is_ok());
        assert!(r.relate_pair(2, 2).is_err());
        assert!(r.relate_to_many(3, &[3, 1, 4]).is_err());
        assert_eq!(r.seconds(3), vec![3]);

        let mut r: Relation<u32, u32> = Relation::new(Cardinality::ManyToOne);
        assert!(r.relate_pair(1, 1).is_ok());
        assert!(r.relate_pair(2, 1).is_ok());
        assert!(r.relate_pair(1, 2).is_err());
        assert_eq!(r.cardinality(), Cardinality::ManyToOne);
        assert_eq!(Cardinality::from_code(2), Some(Cardinality::ManyToOne));
        assert_eq!(
            SmallTopoType::from_code(3).map(SmallTopoType::code),
            Some(3)
        );
    }

    #[test]
    fn coincidence_is_the_larger_tolerance_and_a_nan_tolerance_is_apart() {
        let k = Kernel::default();
        let contact = contact_tol_3d(&k);
        assert_eq!(coincidence_tol_3d(&k, 0.0, 0.0), contact);
        assert_eq!(
            coincidence_tol_3d(&k, 4.0 * contact, contact),
            4.0 * contact
        );
        assert!(within_coincidence_tol(&k, contact, 0.0, 0.0, 1.0));
        assert!(!within_coincidence_tol(
            &k,
            2.0 * contact,
            contact,
            contact,
            1.0
        ));
        // an unknown tolerance never makes two places one, however near they are
        for (zone1, zone2) in [
            (f64::NAN, contact),
            (contact, f64::NAN),
            (f64::NAN, f64::NAN),
        ] {
            assert!(coincidence_tol_3d(&k, zone1, zone2).is_nan());
            assert!(!within_coincidence_tol(&k, 0.0, zone1, zone2, 1.0));
        }
        assert!(!within_coincidence_tol(&k, f64::NAN, contact, contact, 1.0));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
