
    use super::*;
    use crate::geom::attribute::ObjectKey;

    fn hermite() -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            3,
        ))
    }

    fn cubic() -> Curve {
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, -1.0, 0.0),
            Vec3::new(3.0, 0.0, 1.0),
        ];
        let c = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 3,
            control_points: &pts,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[4, 4],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        Curve::from(c)
    }

    fn evaluation_owner(key: u64) -> ObjectRef {
        ObjectRef {
            type_code: EDGE_TYPE,
            key: ObjectKey(key),
        }
    }

    fn noncanonical_evaluation_curve(dim: u64) -> Curve {
        let mut b = BSplineCurve::create_canonical(&CanonicalData {
            dim,
            degree: 1,
            control_points: &[Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.0), Vec3::Y],
            form: BSplineCurveForm::PolylineForm,
            knot_multiplicities: &[2, 1, 1, 2],
            knots: &[0.0, 0.25, 0.75, 1.0],
            knot_type: KnotType::UniformKnots,
            weights: None,
            trim: None,
        })
        .unwrap();
        b.get_or_create_gw_nurb()
            .unwrap()
            .knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.5, 0.5 + 1e-14, 1.0, 1.0]);
        b.set_out_of_bounds_enabled(true);
        // This fixture must expose the ordinary copy constructor's knot fix-up.
        assert_ne!(
            b.gw_nurb().unwrap().knots(),
            b.clone().gw_nurb().unwrap().knots()
        );
        let mut c = Curve::from(b);
        let _ = c.set_owner(Some(evaluation_owner(1)), None);
        c
    }

    fn evaluation_bspline(c: &Curve) -> &BSplineCurve {
        let CurveKind::BSpline(b) = c.kind() else {
            panic!("expected B-spline");
        };
        b
    }

    #[test]
    fn evaluation_copy_keeps_nested_knots_flags_and_owners() {
        use crate::curve::projected_curve::OwnsCurve;
        let mut offset = OffsetCurve::new(
            3,
            noncanonical_evaluation_curve(3),
            Extent1d::from_raw(0.0, 1.0),
            Vec3::Z,
            0.125,
            true,
        )
        .unwrap();
        let _ = offset.reverse_parameterization(&Extent1d::from_raw(0.0, 1.0));
        let mut offset = Curve::from(offset);
        let _ = offset.set_owner(Some(evaluation_owner(2)), None);
        let mut source = Curve::from(
            ProjectedCurve::new(
                offset,
                Some(Vec3::ZERO),
                Some(Vec3::Z),
                Some(Vec3::X),
                ProjectionType::Parallel,
                OwnsCurve::Unsure,
            )
            .unwrap(),
        );
        let _ = source.set_owner(Some(evaluation_owner(3)), None);
        let copy = source.clone_for_evaluation().unwrap();
        assert_eq!(copy.owner(), source.owner());
        assert_eq!(copy.type_code(), PROJECTED_CURVE_TYPE);
        let CurveKind::Projected(projected) = copy.kind() else {
            panic!("expected projection");
        };
        assert_eq!(projected.owns_curve(), OwnsCurve::Unsure);
        assert_eq!(projected.curve().owner(), Some(evaluation_owner(2)));
        let CurveKind::Offset(offset) = projected.curve().kind() else {
            panic!("expected offset");
        };
        assert_eq!(offset.reversed_flag(), 1);
        assert_eq!(offset.owns_curve(), 1);
        let base = offset.base_curve().unwrap();
        assert_eq!(base.owner(), Some(evaluation_owner(1)));
        let b = evaluation_bspline(base);
        assert_eq!(
            b.gw_nurb().unwrap().knots(),
            &[0.0, 0.0, 0.5, 0.5 + 1e-14, 1.0, 1.0]
        );
        assert!(b.is_out_of_bounds_enabled());
        assert_eq!(b.knot_type(), KnotType::UniformKnots);
        assert_eq!(b.form(), BSplineCurveForm::PolylineForm);
        let k = Kernel::default();
        for t in [0.125, 0.25, 0.75, 0.875] {
            assert_eq!(
                source.evaluate(&k, t, 1, true, false).unwrap(),
                copy.evaluate(&k, t, 1, true, false).unwrap()
            );
        }
        // The public copy-constructor semantics remain unchanged.
        assert_eq!(source.clone().owner(), None);
    }

    #[test]
    fn evaluation_copy_preserves_composite_segment_state() {
        let mut composite = CompositeCurve::with_curves(
            3,
            vec![
                noncanonical_evaluation_curve(3),
                Curve::from(OffsetCurve::empty()),
            ],
            true,
            Some(&[false, true]),
            Some(&[0.125, 0.25]),
        )
        .unwrap();
        // (set_segment takes a whole segment; a plain Clone would reset the curve's
        // owner and fix up its knots, so copy the curve exactly)
        let mut first = composite.segment(0).unwrap().clone();
        first.curve = composite
            .segment(0)
            .unwrap()
            .curve
            .clone_for_evaluation()
            .unwrap();
        first.transition = ContinuityType::C1;
        first.owns_curve = true;
        composite.set_segment(0, first).unwrap();
        let source = Curve::from(composite);
        let copy = source.clone_for_evaluation().unwrap();
        let CurveKind::Composite(composite) = copy.kind() else {
            panic!("expected composite");
        };
        assert!(composite.is_closed());
        let segment = &composite.segments()[0];
        assert_eq!(segment.transition, ContinuityType::C1);
        assert!(!segment.same_sense);
        assert!(segment.owns_curve);
        assert_eq!((segment.gap_start, segment.gap_end), (0.25, 0.125));
        assert_eq!(segment.curve.owner(), Some(evaluation_owner(1)));
        assert_eq!(
            evaluation_bspline(&segment.curve)
                .gw_nurb()
                .unwrap()
                .knots()[3],
            0.5 + 1e-14
        );
        let CurveKind::Offset(empty) = composite.segments()[1].curve.kind() else {
            panic!("expected empty offset");
        };
        assert!(empty.base_curve().is_none());
        assert_eq!((empty.owns_curve(), empty.reversed_flag()), (2, 2));
    }

    #[test]
    fn evaluation_copy_keeps_iso_and_curve_on_surface_data() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::surface::{Surface, SurfaceKind};
        let mut patch = BSplineSurface::create_bilinear_surface(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        patch.get_or_create_gw_nurb().unwrap().u_knots_mut()[1] = 1e-14;
        let mut surface = Surface::from(patch.clone_exact());
        let face = ObjectRef {
            type_code: crate::geom::assert_array::labels::FACE_TYPE,
            key: ObjectKey(4),
        };
        surface.set_owner(Some(face));
        surface.set_owner_zone_tol_3d(Some(0.125));
        let source = Curve::from(
            IsoCurve::from_surface(
                &Kernel::default(),
                surface,
                SurfParamType::U,
                0.25,
                false,
                false,
            )
            .unwrap(),
        );
        let copy = source.clone_for_evaluation().unwrap();
        let CurveKind::Iso(iso) = copy.kind() else {
            panic!("expected iso curve");
        };
        assert!(!iso.from_left());
        assert_eq!(iso.iso_parameter(), 0.25);
        assert_eq!(iso.surface().owner(), Some(face));
        assert_eq!(iso.surface().owner_zone_tol_3d(), Some(0.125));
        let SurfaceKind::BSpline(b) = iso.surface().kind() else {
            panic!("expected B-spline surface");
        };
        assert_eq!(b.gw_nurb().unwrap().u_knots()[1], 1e-14);
        let mut on_surface = CrvOnSurf::new(
            &Kernel::default(),
            noncanonical_evaluation_curve(2),
            Surface::from(patch),
            None,
            3,
        )
        .unwrap();
        on_surface.set_breaks_cache(true, vec![0.25, 0.75]);
        let copy = Curve::from(on_surface).clone_for_evaluation().unwrap();
        let CurveKind::CrvOnSurf(c) = copy.kind() else {
            panic!("expected curve on surface");
        };
        assert_eq!(c.owner_flag(), 3);
        assert!(c.need_breaks());
        assert_eq!(c.breaks(), &[0.25, 0.75]);
        assert_eq!(c.uv_curve().owner(), Some(evaluation_owner(1)));
        assert_eq!(
            evaluation_bspline(c.uv_curve()).gw_nurb().unwrap().knots()[3],
            0.5 + 1e-14
        );
        let SurfaceKind::BSpline(base) = c.surface().kind() else {
            panic!("expected B-spline surface");
        };
        assert_eq!(base.gw_nurb().unwrap().u_knots()[1], 1e-14);
    }

    #[test]
    fn evaluation_copy_keeps_and_bounds_volume_chains() {
        use crate::surface::volume::{Volume, VolumeKind};
        let mut volume = Volume::new(VolumeKind::Base);
        let _ = volume.set_owner(Some(evaluation_owner(5)));
        // the longest chain a curve in a volume may hold (the volume sits at depth 1)
        for _ in 0..crate::surface::surface::p2::MAX_GEOMETRY_NESTING - 1 {
            volume = Volume::with_maps(VolumeKind::Base, None, Some(volume)).unwrap();
        }
        let mut c = CrvInVolume::new(noncanonical_evaluation_curve(3), true, volume, 0, 7).unwrap();
        c.set_breaks_cache(true, vec![0.25], vec![ContinuityType::C1]);
        let source = Curve::from(c);
        let copy = source.clone_for_evaluation().unwrap();
        let CurveKind::CrvInVolume(c) = copy.kind() else {
            panic!("expected curve in volume");
        };
        assert_eq!(c.owner_flag(), 7);
        assert!(c.need_breaks());
        assert_eq!(c.breaks(), &[0.25]);
        assert_eq!(c.conts(), &[ContinuityType::C1]);
        assert_eq!(c.curve().owner(), Some(evaluation_owner(1)));
        assert_eq!(
            evaluation_bspline(c.curve()).gw_nurb().unwrap().knots()[3],
            0.5 + 1e-14
        );
        let mut last = c.volume();
        while let Some(next) = last.next_map() {
            last = next;
        }
        assert_eq!(last.owner(), Some(evaluation_owner(5)));
        // One more wrapper would nest past the bound: construction refuses it, so a
        // too-deep chain never reaches the evaluation copy (or its drop).
        assert!(matches!(
            OffsetCurve::new(3, source, Extent1d::from_raw(0.0, 1.0), Vec3::Z, 0.0, true),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn evaluation_copy_depth_bound_spans_curve_and_surface_branches() {
        use crate::surface::surf_of_extrusion::SurfOfExtrusion;
        use crate::surface::surface::p2::MAX_GEOMETRY_NESTING;
        use crate::surface::surface::Surface;
        // Alternate curve and surface wrappers (two nesting levels per iso curve over
        // an extrusion) until the iso constructor refuses, then top up with offsets
        // until those refuse: construction bounds the mixed chain at the shared limit.
        let mut curve = hermite();
        let mut levels = 0;
        loop {
            let mut s = SurfOfExtrusion::empty();
            s.gen_curve = Some(curve.clone());
            let k = Kernel::default();
            match IsoCurve::from_surface(&k, Surface::from(s), SurfParamType::U, 0.0, true, false) {
                Ok(iso) => curve = Curve::from(iso),
                Err(e) => {
                    assert!(matches!(e, SolidError::InvalidInput { .. }));
                    break;
                }
            }
            levels += 2;
            assert!(levels <= MAX_GEOMETRY_NESTING);
        }
        loop {
            match OffsetCurve::new(
                3,
                curve.clone(),
                Extent1d::from_raw(0.0, 1.0),
                Vec3::Z,
                0.0,
                true,
            ) {
                Ok(off) => curve = Curve::from(off),
                Err(e) => {
                    assert!(matches!(e, SolidError::InvalidInput { .. }));
                    break;
                }
            }
            levels += 1;
            assert!(levels <= MAX_GEOMETRY_NESTING);
        }
        // the deepest buildable chain still copies; one level more is refused above
        assert!(curve.clone_for_evaluation().is_ok());
        // Exercise extreme initial counters without overflowing depth + 1.
        assert!(hermite().clone_for_evaluation_depth(usize::MAX).is_err());
    }

    #[test]
    fn dispatcher_rejects_huge_derivative_orders() {
        // fuzz (curve_p2, offset_curve, projected_curve): a Hermite kind evaluated with
        // `n = 2^31` / `usize::MAX` sized the output allocation
        let h = hermite();
        for n in [crate::curve::MAX_EVAL_DERIVS + 1, 1 << 31, usize::MAX] {
            assert!(matches!(
                h.evaluate(&Kernel::default(), 0.5, n, true, true),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert_eq!(
            h.evaluate(&Kernel::default(), 0.5, 6, true, true)
                .unwrap()
                .len(),
            7
        );
    }

    #[test]
    fn type_queries() {
        let k = &Kernel::default();
        let h = hermite();
        assert_eq!(h.type_code(), HERMITE_CURVE_TYPE);
        assert!(h.is_kind_of(TYPE) && h.is_kind_of(HERMITE_CURVE_TYPE));
        assert!(!h.is_kind_of(BSPLINE_CURVE_TYPE));
        assert!(is_kind_of(a_object::TYPE));
        assert_eq!(h.degree().unwrap(), 3);
        assert_eq!(h.number_control_points().unwrap(), 0);
        assert_eq!(h.number_natural_knots(k).unwrap(), 2);
        assert!(!h.is_rational().unwrap());
        let b = cubic();
        assert!(b.approx_eq(k, &b.clone()).unwrap() && !b.approx_eq(k, &h).unwrap());
        let k = Kernel::default();
        assert!(h.copy(&k).is_err() && b.copy(&k).is_ok());
    }

    #[test]
    fn owner_links() {
        let mut c = cubic();
        let edge = ObjectRef {
            type_code: EDGE_TYPE,
            key: ObjectKey(7),
        };
        let (prev, change) = c.set_owner(Some(edge), None);
        assert!(prev.is_none() && change.is_some());
        assert_eq!(c.edge(|_| None).unwrap(), Some(edge));
        assert!(c.clone().owner().is_none());

        // a generated curve owned by a curve owned by the edge
        let owner_curve = ObjectRef {
            type_code: BSPLINE_CURVE_TYPE,
            key: ObjectKey(3),
        };
        let mut g = hermite();
        let _ = g.set_owner(Some(owner_curve), None);
        assert_eq!(
            g.edge(|o| (o == owner_curve).then_some(edge)).unwrap(),
            Some(edge)
        );
        // a cycle is an error
        assert!(g.edge(|_| Some(owner_curve)).is_err());
    }

    #[test]
    fn issue_2009_unevaluable_curve_has_no_length() {
        // tangency-labs/smlib 8311f8e (SmCurve::ApproximateLength): a curve that cannot
        // be evaluated has no length (SM_UNDEF_DOUBLE); upstream sums distances
        // between unset points.
        let empty = Curve::from(BSplineCurve::new(3));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let on = Kernel::default();
        let (len_on, turn) = approximate_length(&on, &empty, &ivl, 5, false).unwrap();
        assert_eq!(len_on, crate::math::UNDEF_DOUBLE);
        assert!(turn.is_none());
    }

    #[test]
    fn length_and_step_off() {
        let k = &Kernel::default();
        let b = cubic();
        let ivl = b.natural_interval();
        let (len, turn) = b.approximate_length(k, &ivl, 64, false).unwrap();
        assert!(len > 3.0 && turn.is_none());
        let s = euclidian_step_off(k, &b, &ivl, 0.0, true, 1.0, 1e-10).unwrap();
        assert!(s.converged);
        let p0 = b.evaluate_point(k, 0.0).unwrap();
        let p1 = b.evaluate_point(k, s.end_param).unwrap();
        assert!((p0.distance(p1) - 1.0).abs() < 1e-8);
    }

    #[test]
    fn continuity_of_a_curve_with_itself() {
        let k = &Kernel::default();
        let b = cubic();
        let c = evaluate_continuity(k, &b, 0.5, true, &b, 0.5, false, 0.5).unwrap();
        assert!(c.continuity as i32 >= ContinuityType::C1 as i32);
    }

    #[test]
    fn stacks_and_bezier_assembly() {
        let mut stack = Vec::new();
        push_point(
            1.0,
            [Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)],
            &mut stack,
        );
        push_point(2.0, [Vec3::ZERO, Vec3::ZERO], &mut stack);
        assert_eq!(stack_look(&stack).unwrap().0, 2.0);
        assert_eq!(pop_stack(&mut stack).unwrap().0, 2.0);
        let (t, pv) = pop_stack(&mut stack).unwrap();
        assert_eq!((t, pv[1].z), (1.0, 6.0));
        assert!(pop_stack(&mut stack).is_err());

        let mut poly = Vec::new();
        let mut knots = Vec::new();
        let a = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        let b = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        let c = [Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)];
        add_to_curve(a, b, 0.0, 1.0, &mut poly, &mut knots).unwrap();
        add_to_curve(b, c, 1.0, 2.0, &mut poly, &mut knots).unwrap();
        assert!(add_to_curve(a, b, 5.0, 6.0, &mut poly, &mut knots).is_err());
        assert_eq!((poly.len(), knots.len()), (7, 3));
        let crv = flush_crv(1e-6, &mut poly, &mut knots, true)
            .unwrap()
            .unwrap();
        assert!(poly.is_empty() && knots.is_empty());
        assert!((crv.evaluate_point(1.5).unwrap().x - 1.5).abs() < 1e-12);
    }

    #[test]
    fn test_params_and_steps() {
        assert_eq!(find_test_params(0.0, 1.0, &[]), vec![0.0, 1.0]);
        let p = find_test_params(0.0, 2.0, &[0.0, 1.0, 2.0]);
        assert_eq!(p.len(), 8);
        let r = test_step(
            1.0,
            [Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)],
            [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)],
            0.0,
            10.0,
            0.0,
        );
        assert_eq!(r, TessStepResult::Cut);
        let (u, l) = unitize_tangent(
            [Vec3::ZERO, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)],
            Vec3::new(0.0, 1.0, 0.0),
        );
        assert_eq!((u, l), (Vec3::new(0.0, 1.0, 0.0), 0.0));
        assert_eq!(
            proj_signed_angle(
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::ZERO
            )
            .unwrap(),
            BIG_DOUBLE
        );
    }

    /// #28764 (review): a drop's side is a pole only where the surface's own singularity test finds
    /// its row collapsed, wherever the part lies. A unit square moved 1e9 from the origin has no
    /// pole (a tolerance growing with the distance from the origin, 15 there, called its unit
    /// sides collapsed), and a patch whose `v = 0` row is one point has its pole there as well.
    #[test]
    fn a_pole_is_judged_by_the_surface_not_by_its_distance_from_the_origin() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let k = Kernel::default();
        for o in [Vec3::ZERO, Vec3::new(1e9, 1e9, 1e9)] {
            let square = BSplineSurface::create_bilinear_surface(
                o,
                o + Vec3::X,
                o + Vec3::Y,
                o + Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap();
            let (mut square_natural_domain, mut square_pole_sides) = (None, None);
            for uv in [
                Point2::new(0.5, 0.0),
                Point2::new(0.0, 0.5),
                Point2::new(1.0, 1.0),
            ] {
                assert!(
                    !on_pole(
                        &k,
                        &square,
                        &square.natural_uv_domain(),
                        uv,
                        &mut square_natural_domain,
                        &mut square_pole_sides
                    )
                    .unwrap(),
                    "square at {o:?}: {uv:?} called a pole"
                );
            }
            let pole = BSplineSurface::create_bilinear_surface(
                o,
                o,
                o + Vec3::Y,
                o + Vec3::new(1.0, 1.0, 0.0),
            )
            .unwrap();
            let (mut pole_natural_domain, mut pole_pole_sides) = (None, None);
            assert!(
                on_pole(
                    &k,
                    &pole,
                    &pole.natural_uv_domain(),
                    Point2::new(0.3, 0.0),
                    &mut pole_natural_domain,
                    &mut pole_pole_sides,
                )
                .unwrap(),
                "pole at {o:?} missed"
            );
            assert!(
                !on_pole(
                    &k,
                    &pole,
                    &pole.natural_uv_domain(),
                    Point2::new(0.3, 0.5),
                    &mut pole_natural_domain,
                    &mut pole_pole_sides,
                )
                .unwrap(),
                "inside at {o:?} called a pole"
            );
            assert!(
                !on_pole(
                    &k,
                    &pole,
                    &pole.natural_uv_domain(),
                    Point2::new(0.3, 1.0),
                    &mut pole_natural_domain,
                    &mut pole_pole_sides,
                )
                .unwrap(),
                "far side at {o:?} called a pole"
            );
        }
    }

    #[test]
    fn split_and_surface_distance() {
        let k = Kernel::default();
        let mut b = cubic();
        let tail = b.create_by_split_curve(&k, 0.5).unwrap();
        assert_eq!(b.natural_interval().max(), 0.5);
        assert_eq!(tail.natural_interval().min(), 0.5);
        let mut h = hermite();
        assert!(h.create_by_split_curve(&k, 0.5).is_err());
        assert!(h.create_by_split_curve(&k, 1.0).is_err());
        let srf = crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        let line = Curve::from(
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 1.0), None)
                .unwrap(),
        );
        let gap = line
            .surface_max_distance_between(
                &Kernel::default(),
                &Extent1d::from_min_max(0.0, 1.0),
                &srf,
                &srf.natural_uv_domain(),
                2,
                None,
            )
            .unwrap();
        assert_eq!(gap.max_distance, 1.0);
    }

    /// Curve handles that cannot report their curve's natural interval (as
    /// `FilletObject` and `LoopObject` cannot) still get `IdenticalSolutions`' interval
    /// from the curve their tree decomposes, as upstream reads it from the `SmCurve`:
    /// a curve/curve intersection naming them merges as one naming interval-carrying
    /// handles.
    #[test]
    fn curve_intersection_reads_bare_handles_intervals_from_the_trees() {
        use crate::curve::curve::p8::CurveIntersectOptions;
        use crate::geom::solution_array::ObjectKind;

        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Bare {
            A,
            B,
        }
        impl SolutionObject for Bare {
            fn kind(&self) -> ObjectKind {
                ObjectKind::Curve
            }
        }
        #[derive(Debug, Clone, Copy, PartialEq)]
        struct Named(u8, Extent1d);
        impl SolutionObject for Named {
            fn kind(&self) -> ObjectKind {
                ObjectKind::Curve
            }
            fn natural_interval(&self) -> Option<Extent1d> {
                Some(self.1)
            }
        }

        fn params<O>(sols: &[Solution<O>]) -> Vec<(u64, u64, u64)> {
            sols.iter()
                .map(|s| {
                    (
                        s.start.parameters[0].to_bits(),
                        s.start.parameters[1].to_bits(),
                        s.start.solution_value.to_bits(),
                    )
                })
                .collect()
        }

        // two planar cubic waves, y = +-c * 6t(1-t)(1-2t) over x = 3t: they cross at
        // t = 0, 1/2 and 1 (several solutions naming the same pair of curves)
        let wave = |c: f64| {
            let pts = [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 2.0 * c, 0.0),
                Vec3::new(2.0, -2.0 * c, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
            ];
            Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 3,
                    control_points: &pts,
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &[4, 4],
                    knots: &[0.0, 1.0],
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            )
        };
        let (a, b) = (wave(1.0), wave(-0.5));
        let k = Kernel::default();
        let (ia, ib) = (a.natural_interval(), b.natural_interval());
        let named = a
            .global_curve_intersect(
                &k,
                &ia,
                &b,
                &ib,
                1e-6,
                &CurveIntersectOptions {
                    handles: [Some(Named(0, ia)), Some(Named(1, ib))],
                    ..CurveIntersectOptions::default()
                },
            )
            .unwrap();
        let bare = a
            .global_curve_intersect(
                &k,
                &ia,
                &b,
                &ib,
                1e-6,
                &CurveIntersectOptions {
                    handles: [Some(Bare::A), Some(Bare::B)],
                    ..CurveIntersectOptions::default()
                },
            )
            .unwrap();
        assert!(named.len() >= 2, "{named:?}");
        assert_eq!(params(bare.as_slice()), params(named.as_slice()));
    }

    fn wr35_curve_node_tree(
        bbox: Extent3d,
        ends: [Point3; 2],
        max_turning_angle_deg: f64,
    ) -> (Tree<crate::geom::solution_array::OperandObject>, Branch) {
        use crate::curve::curve_cache::BezierAux1d;
        use crate::geom::tree::{CurveSpanRef, NodeGeomType, TreeOwner};

        let mut tree = Tree::new(Some(TreeOwner::CurveCache));
        let aux = BezierAux1d {
            max_turning_angle_deg,
            interval: Extent1d::from_min_max(0.0, 1.0),
            ends,
            ..BezierAux1d::default()
        };
        tree.set_curve_data(Vec::new(), vec![aux], None);
        let id = tree.add_node(TreeNode {
            parent: None,
            child1: None,
            child2: None,
            bbox,
            aux_type: AuxDataType::CurveData,
            data: NodeData::Curve(CurveSpanRef::Parent(0)),
            geom_type: NodeGeomType::None,
        });
        tree.set_top_node(Some(id));
        let mut branch = Branch::default();
        branch[0] = Some(id);
        (tree, branch)
    }

    #[test]
    fn wr35_base_opt_vectors() {
        use crate::curve::curve::p5::make_curve_cache;
        use crate::geom::global_solver::SolveRequest;
        use crate::geom::solution_array::{OperandObject, SolutionArray};

        let k_on = Kernel::default();

        let crv = cubic();
        let ivl = crv.natural_interval();
        let cache = make_curve_cache::<OperandObject>(&k_on, &crv, None).unwrap();
        let tree = cache.tree().unwrap();

        let mut gs_on = CurvePropertyGs::new(
            &k_on,
            tree,
            ivl,
            CurvePropertyType::PerpendicularToVector,
            None,
            vec![Vec3::X],
        )
        .with_curve(&crv);
        assert_eq!(gs_on.base.opt_vectors, vec![Vec3::X]);
        assert_eq!(gs_on.base.opt_vector(0).unwrap(), Vec3::X);

        let mut sols = SolutionArray::new();
        let req = SolveRequest {
            operation: SolverOperation::Find,
            solution_requested: SolutionRequested::All,
            tolerance_3d: 1e-6,
            best_answer_so_far_sq: BIG_DOUBLE,
            opt_vectors: &[Vec3::X],
        };
        gs_on.solve_it(&req, &mut sols).unwrap();
        assert_eq!(gs_on.base.opt_vector(0).unwrap(), Vec3::X);
    }

    #[test]
    fn wr35_angle_minimize_eight_corners_keeps_valid_branch() {
        use crate::curve::curve::p7::PropertyAnalysisOptions;
        use crate::geom::solution_array::OperandObject;

        let k_on = Kernel::default();
        let ivl = Extent1d::from_min_max(0.0, 1.0);

        // Plane y + z = 0: j == k corners (y=1, z=-3) and (y=2, z=-1) have angle^2 > 0.10,
        // while (j=0, k=1) -> (y=1, z=-1) lies on the plane with angle = 0.
        let min_plane = Vec3::new(0.0, 1.0, -3.0);
        let max_plane = Vec3::new(1.0, 2.0, -1.0);
        let bbox_plane = Extent3d::from_points(min_plane, max_plane);
        let (tree_plane, branch_plane) =
            wr35_curve_node_tree(bbox_plane, [Vec3::ZERO, Vec3::X], 0.0);
        let plane_normal = Vec3::new(0.0, 1.0, 1.0).unitize().unwrap();
        let plane_vecs = vec![Vec3::ZERO, Vec3::X, plane_normal];

        let mut gs_on = CurvePropertyGs::new(
            &k_on,
            &tree_plane,
            ivl,
            CurvePropertyType::MinimizeAngleToPlane,
            None,
            plane_vecs.clone(),
        );
        gs_on.base.best_answer_so_far_sq = 0.01;
        assert!(gs_on.may_contain_answers(&branch_plane).unwrap());

        // Directed / CCW angle from +Y around +X on [1, 2] x [1, 3]: j == k corners give
        // atan2(1, 1)^2 = 0.617 and atan2(3, 2)^2 = 0.966, while (j=1, k=0) -> (2, 1)
        // gives atan2(1, 2)^2 = 0.215 < 0.40.
        let min_dir = Vec3::new(0.0, 1.0, 1.0);
        let max_dir = Vec3::new(1.0, 2.0, 3.0);
        let bbox_dir = Extent3d::from_points(min_dir, max_dir);
        let (td, branch_dir) = wr35_curve_node_tree(bbox_dir, [Vec3::ZERO, Vec3::X], 0.0);
        let dv = vec![Vec3::ZERO, Vec3::X, Vec3::Y];
        for prop in [
            CurvePropertyType::MinimizeDirectedAngle,
            CurvePropertyType::MinimizeCcwAngle,
        ] {
            let mut on = CurvePropertyGs::new(&k_on, &td, ivl, prop, None, dv.clone());
            on.base.best_answer_so_far_sq = 0.40;
            assert!(on.may_contain_answers(&branch_dir).unwrap());
        }

        // End-to-end two-span polyline: span 0 visits first and sets best_sq ~ 0.0122 at
        // t = 0; span 1 reaches y + z = 0 (angle 0) at t = 1, which is the (j=0, k=1)
        // corner of span 1's box [1, 2] x [1, 2] x [-20, -1].
        let poly_pts = [
            Vec3::new(0.0, 2.0, -2.5),
            Vec3::new(1.0, 2.0, -20.0),
            Vec3::new(2.0, 1.0, -1.0),
        ];
        let poly = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &poly_pts,
                form: BSplineCurveForm::PolylineForm,
                knot_multiplicities: &[2, 1, 2],
                knots: &[0.0, 0.5, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let opts: PropertyAnalysisOptions<'_, OperandObject> = PropertyAnalysisOptions {
            opt_vectors: &plane_vecs,
            ..PropertyAnalysisOptions::default()
        };

        let res_on = poly
            .global_property_analysis(
                &k_on,
                &ivl,
                CurvePropertyType::MinimizeAngleToPlane,
                1e-6,
                &opts,
            )
            .unwrap();
        let best_on = res_on.solutions.get_at(0).unwrap();
        assert!((best_on.start.param(0).unwrap() - 1.0).abs() < 1e-9);
        assert!(best_on.start.solution_value.abs() < 1e-12);
    }

    #[test]
    fn wr35_perpendicular_and_maxima_to_plane_convert_turning_angle_to_radians() {
        let k_on = Kernel::default();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let chord_end = Vec3::new(0.5, 3.0_f64.sqrt() / 2.0, 0.0);
        let bbox = Extent3d::from_points(Vec3::ZERO, chord_end);

        // Chord at 60 deg to +X (120 deg to -X) with 10 deg max turning angle cannot reach
        // 90 deg; pinned code adds 10.0 directly to radians and fails to prune.
        let (tree_10, branch_10) = wr35_curve_node_tree(bbox, [Vec3::ZERO, chord_end], 10.0);
        for dir in [Vec3::X, -Vec3::X] {
            let perp_on = CurvePropertyGs::new(
                &k_on,
                &tree_10,
                ivl,
                CurvePropertyType::PerpendicularToVector,
                None,
                vec![dir],
            );
            assert!(!perp_on.may_contain_answers(&branch_10).unwrap());

            let max_on = CurvePropertyGs::new(
                &k_on,
                &tree_10,
                ivl,
                CurvePropertyType::MaximaToPlane,
                None,
                vec![Vec3::ZERO, dir],
            );
            assert!(!max_on.may_contain_answers(&branch_10).unwrap());
        }

        // 35 deg turning angle around a 60 deg chord ([25 deg, 95 deg]) brackets 90 deg,
        // and 95 deg exceeds the 90 deg early-accept guard: both stay kept.
        for turn_deg in [35.0, 95.0] {
            let (tree_keep, branch_keep) =
                wr35_curve_node_tree(bbox, [Vec3::ZERO, chord_end], turn_deg);
            let perp_on = CurvePropertyGs::new(
                &k_on,
                &tree_keep,
                ivl,
                CurvePropertyType::PerpendicularToVector,
                None,
                vec![Vec3::X],
            );
            let max_on = CurvePropertyGs::new(
                &k_on,
                &tree_keep,
                ivl,
                CurvePropertyType::MaximaToPlane,
                None,
                vec![Vec3::ZERO, Vec3::X],
            );
            assert!(perp_on.may_contain_answers(&branch_keep).unwrap());
            assert!(max_on.may_contain_answers(&branch_keep).unwrap());
        }
    }

    #[test]
    fn wr35_global_property_analysis_perpendicular_and_maxima_preserve_solutions_and_prune() {
        use crate::curve::curve::p5::make_curve_cache;
        use crate::curve::curve::p7::PropertyAnalysisOptions;
        use crate::geom::global_solver::SolveRequest;
        use crate::geom::solution_array::{OperandObject, SolutionArray};

        // Exact 4-span quadratic B-spline for C(t) = (t, 0.5 * (t - 0.5)^2, 0) on [0, 4]:
        // C'(t) . Y = t - 0.5 vanishes uniquely at t = 0.5, while the [2, 4] subtree stays
        // far from perpendicular to Y (chord ~21.8 deg to Y, turning angle ~17.7 deg).
        let pts = [
            Vec3::new(0.0, 0.125, 0.0),
            Vec3::new(0.5, -0.125, 0.0),
            Vec3::new(1.0, 0.125, 0.0),
            Vec3::new(1.5, 0.375, 0.0),
            Vec3::new(2.0, 1.125, 0.0),
            Vec3::new(2.5, 1.875, 0.0),
            Vec3::new(3.0, 3.125, 0.0),
            Vec3::new(3.5, 4.375, 0.0),
            Vec3::new(4.0, 6.125, 0.0),
        ];
        let parabola = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &pts,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 2, 2, 2, 3],
                knots: &[0.0, 1.0, 2.0, 3.0, 4.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let ivl = parabola.natural_interval();
        let k_on = Kernel::default();
        let cache = make_curve_cache::<OperandObject>(&k_on, &parabola, None).unwrap();
        let tree = cache.tree().unwrap();

        let cases = [
            (CurvePropertyType::PerpendicularToVector, vec![Vec3::Y]),
            (CurvePropertyType::MaximaToPlane, vec![Vec3::ZERO, Vec3::Y]),
        ];
        for (prop, vecs) in cases {
            let opts: PropertyAnalysisOptions<'_, OperandObject> = PropertyAnalysisOptions {
                opt_vectors: &vecs,
                ..PropertyAnalysisOptions::default()
            };
            let res_on = parabola
                .global_property_analysis(&k_on, &ivl, prop, 1e-6, &opts)
                .unwrap();
            assert_eq!(res_on.solutions.len(), 1);
            let sol_on = res_on.solutions.get_at(0).unwrap();
            let t_on = sol_on.start.param(0).unwrap();
            assert!((t_on - 0.5).abs() < 1e-9);
            let deriv = parabola.evaluate(&k_on, t_on, 1, true, true).unwrap();
            assert!(deriv[1].dot(Vec3::Y).abs() < 1e-9);

            let gs_on = CurvePropertyGs::new(&k_on, tree, ivl, prop, None, vecs.clone());
            let mut gs_on = gs_on.with_curve(&parabola);
            let mut sols_on = SolutionArray::new();
            let req_on = SolveRequest {
                operation: SolverOperation::Find,
                solution_requested: SolutionRequested::All,
                tolerance_3d: 1e-6,
                best_answer_so_far_sq: BIG_DOUBLE,
                opt_vectors: &vecs,
            };
            gs_on.solve_it(&req_on, &mut sols_on).unwrap();
        }
    }

    #[test]
    fn evaluate_into_line_matches_evaluate_bit_for_bit() {
        let k = Kernel::default();
        let line = Curve::from(Line::from_points(
            Point3::new(1.25, -2.5, 3.75),
            Point3::new(11.25, 7.5, -6.25),
            3,
        ));
        for t in [0.0, 0.25, 0.5, 1.0] {
            for nd in 0..=3 {
                let want = line.evaluate(&k, t, nd, true, false).unwrap();
                let mut got = vec![Vec3::new(99.0, 99.0, 99.0); nd + 1];
                line.evaluate_into(&k, t, true, false, &mut got).unwrap();
                assert_eq!(got.len(), want.len());
                for (g, w) in got.iter().zip(&want) {
                    assert_eq!(
                        [g.x.to_bits(), g.y.to_bits(), g.z.to_bits()],
                        [w.x.to_bits(), w.y.to_bits(), w.z.to_bits()]
                    );
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
