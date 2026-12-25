
    use super::*;
    use crate::error::SM_ERR_WARNING;

    #[test]
    fn frame_preserving_offset_moves_both_plane_representations() {
        let plane = rect();
        let uv = Point2::new(0.25, 0.75);
        let before = plane.evaluate_point(uv);
        for distance in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let error = plane.offset_preserving_frame(distance).unwrap_err();
            assert_eq!(
                error.surface_failure(),
                Some(&SurfaceFailure::PlaneOffsetDisplacementNotFinite)
            );
        }
        for distance in [0.0, EFF_ZERO * 0.5, EFF_ZERO * 2.0, -0.2] {
            let offset = plane.offset_preserving_frame(distance).unwrap();
            let expected = if distance.abs() > EFF_ZERO {
                distance
            } else {
                0.0
            };
            let analytic = offset.evaluate_point(uv);
            let spline = offset.base_with_nurb().unwrap().evaluate_point(uv).unwrap();
            assert!((analytic.z - before.z - expected).abs() <= f64::EPSILON);
            assert!((spline.z - analytic.z).abs() <= f64::EPSILON);
        }
    }

    #[test]
    fn translated_spline_rows_give_one_section_in_either_parameter_direction() {
        use crate::nurbs::math::CPoint;
        use crate::surface::plane::spline_section;

        let k = Kernel::default();
        let plane = rect();
        // A quadratic profile and its translate, at z = -1 and z = 3. Their z = 0
        // section is one quarter of the way between corresponding points.
        let row = |z, shift| {
            [(-1.0, shift), (0.0, 1.0 + shift), (1.0, shift)]
                .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, z)))
                .to_vec()
        };
        let mut rows = vec![row(-1.0, 0.0), row(3.0, 2.0)];
        let make = |rows: &[Vec<CPoint>]| {
            BSplineSurface::from_data(
                1,
                2,
                1,
                2,
                3,
                5,
                rows,
                &[4.0, 4.0, 12.0, 12.0],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap()
        };
        let mut spline = make(&rows);
        for swap in [false, true] {
            if swap {
                spline.swap_uv().unwrap();
            }
            let mut domain = Extent2d::from_bounds(5.0, 0.25, 8.0, 0.75);
            if swap {
                domain.transpose();
            }
            let section = spline_section::intersect(
                &k,
                &spline,
                &domain,
                &plane,
                &plane.natural_uv_domain(),
                1e-6,
            )
            .unwrap()
            .unwrap();
            assert_eq!(section.curve_types, [TsectCurveType::Crossing]);
            let c = &section.curves_3d[0];
            let iv = c.natural_interval();
            for f in [0.0, 0.5, 1.0] {
                let t = 0.25 + 0.5 * f;
                let expected = Vec3::new(2.0 * t - 1.0, 0.5 + 2.0 * t * (1.0 - t), 0.0);
                assert!(
                    c.evaluate_point(&k, iv.evaluate(f))
                        .unwrap()
                        .distance(expected)
                        < 1e-12
                );
            }
        }
        // Both profiles still lie in parallel planes, but their middle poles
        // now move by a different vector than their endpoints (a twisted loft).
        let defers = |rows: &[Vec<CPoint>]| {
            let loft = make(rows);
            spline_section::intersect(
                &k,
                &loft,
                &loft.natural_uv_domain(),
                &plane,
                &plane.natural_uv_domain(),
                1e-6,
            )
            .unwrap()
            .is_none()
        };
        let mut twisted = rows.clone();
        twisted[1][1].y += 1e-10;
        assert!(defers(&twisted));
        // The profiles can also remain translates but leave their respective planes.
        for row in &mut rows {
            row[1].z += 0.125;
        }
        assert!(defers(&rows));
    }

    /// #22808: multi-span degree-1 translated closed spline extrusion (such as a periodic
    /// spline wall extended during `local_operation` face offset): the exact isocurve and
    /// both UV curves are extracted in both UV orders, both strictly inside a span and at an
    /// interior knot, while non-monotone heights and open multi-span surfaces defer to
    /// general SSI.
    #[test]
    fn multi_span_translated_spline_rows_give_one_section_in_either_parameter_direction() {
        use crate::nurbs::math::CPoint;
        use crate::surface::plane::spline_section;

        let k = Kernel::default();
        let plane = rect();
        let closed_row = |z, shift| {
            [
                (1.0, shift),
                (0.0, 1.0 + shift),
                (-1.0, shift),
                (1.0, shift),
            ]
            .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, z)))
            .to_vec()
        };
        let multi_rows = vec![
            closed_row(-2.0, 0.0),
            closed_row(0.0, 0.5),
            closed_row(4.0, 1.5),
        ];
        let mut multi = BSplineSurface::from_data(
            2,
            3,
            1,
            2,
            4,
            6,
            &multi_rows,
            &[0.0, 0.0, 1.0, 3.0, 3.0],
            &[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let lifted_dom = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let mut lifted = Plane::new(
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &lifted_dom,
        );
        lifted.make_nurb().unwrap();
        let check_uvs =
            |sec: &SurfaceIntersection, surf: &BSplineSurface, pl: &Plane, expected_z: f64| {
                assert_eq!(sec.curve_types, [TsectCurveType::Crossing]);
                let c = &sec.curves_3d[0];
                let uv_s = sec.surface1_uv_curves[0].as_ref().unwrap();
                let uv_p = sec.surface2_uv_curves[0].as_ref().unwrap();
                let iv = c.natural_interval();
                for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let s = iv.evaluate(t);
                    let p3 = c.evaluate_point(&k, s).unwrap();
                    assert!((p3.z - expected_z).abs() < 1e-12, "z={}", p3.z);
                    let uvs = uv_s.evaluate_point(&k, s).unwrap();
                    let lifted_s = surf.evaluate_point(Point2::new(uvs.x, uvs.y)).unwrap();
                    assert!(lifted_s.distance(p3) < 1e-12);
                    let uvp = uv_p.evaluate_point(&k, s).unwrap();
                    let lifted_p = pl.evaluate_point(Point2::new(uvp.x, uvp.y));
                    assert!(lifted_p.distance(p3) < 1e-12);
                }
            };
        for swap in [false, true] {
            if swap {
                multi.swap_uv().unwrap();
            }
            let dom = multi.natural_uv_domain();
            // Strictly inside the second linear span (z = 2 lies halfway between z = 0 and z = 4).
            let section = spline_section::intersect(&k, &multi, &dom, &lifted, &lifted_dom, 1e-6)
                .unwrap()
                .unwrap();
            check_uvs(&section, &multi, &lifted, 2.0);
            // Exactly at the interior knot (z = 0 lies on row 1).
            let at_knot = spline_section::intersect(
                &k,
                &multi,
                &dom,
                &plane,
                &plane.natural_uv_domain(),
                1e-6,
            )
            .unwrap()
            .unwrap();
            check_uvs(&at_knot, &multi, &plane, 0.0);
        }
        // Non-monotone multi-span heights (plane crosses twice) must defer.
        let folded_rows = vec![
            closed_row(-1.0, 0.0),
            closed_row(2.0, 0.5),
            closed_row(-1.0, 1.0),
        ];
        let folded = BSplineSurface::from_data(
            2,
            3,
            1,
            2,
            4,
            6,
            &folded_rows,
            &[0.0, 0.0, 1.0, 2.0, 2.0],
            &[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(spline_section::intersect(
            &k,
            &folded,
            &folded.natural_uv_domain(),
            &plane,
            &plane.natural_uv_domain(),
            1e-6,
        )
        .unwrap()
        .is_none());
        // Open multi-span translated extrusions must defer to general SSI.
        let open_row = |z, shift| {
            [(-1.0, shift), (0.0, 1.0 + shift), (1.0, shift)]
                .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, z)))
                .to_vec()
        };
        let open_multi = BSplineSurface::from_data(
            2,
            2,
            1,
            2,
            4,
            5,
            &[open_row(-2.0, 0.0), open_row(0.0, 0.5), open_row(4.0, 1.5)],
            &[0.0, 0.0, 1.0, 3.0, 3.0],
            &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        assert!(spline_section::intersect(
            &k,
            &open_multi,
            &open_multi.natural_uv_domain(),
            &lifted,
            &lifted_dom,
            1e-6,
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn a_section_with_an_isolated_endpoint_and_a_crossing_defers_to_the_full_intersector() {
        use crate::nurbs::math::CPoint;
        use crate::surface::plane::spline_section;

        let k = Kernel::default();
        let plane = rect();
        // The quadratic (t, t(1/2-t)) lies in y <= 0 at t=0 and over [1/2,1].
        let rows = [-1.0, 1.0].map(|z| {
            [(0.0, 0.0), (0.5, 0.25), (1.0, -0.5)]
                .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, z)))
                .to_vec()
        });
        let spline = BSplineSurface::from_data(
            1,
            2,
            1,
            2,
            3,
            5,
            &rows,
            &[0., 0., 1., 1.],
            &[0., 0., 0., 1., 1., 1.],
        )
        .unwrap();
        let section = spline_section::intersect(
            &k,
            &spline,
            &spline.natural_uv_domain(),
            &plane,
            &Extent2d::from_bounds(-1., -2., 2., 0.),
            1e-6,
        )
        .unwrap();
        assert!(
            section.is_none(),
            "a crossing alone would lose the endpoint contact"
        );
    }

    #[test]
    fn spline_sections_distinguish_a_thin_plane_patch_from_a_failed_boundary_solve() {
        use crate::nurbs::math::CPoint;
        use crate::surface::surface::p2::base_global_surface_intersect;

        let k = Kernel::default();
        let rows = [-1.0, 1.0].map(|z| {
            [(-1.0, 0.0), (0.0, 1.0), (1.0, 0.0)]
                .map(|(x, y)| CPoint::from_point(Vec3::new(x, y, z)))
                .to_vec()
        });
        let spline = BSplineSurface::from_data(
            1,
            2,
            1,
            2,
            3,
            5,
            &rows,
            &[0., 0., 1., 1.],
            &[0., 0., 0., 1., 1., 1.],
        )
        .unwrap();
        let domain = spline.natural_uv_domain();
        let loft = Surface::from(spline);
        let plane = Surface::from(rect());
        // Both horizontal sides meet the parabola at its ends within tolerance.
        let thin = loft
            .global_surface_intersect(
                &k,
                &domain,
                &plane,
                &Extent2d::from_bounds(-1., 0., 1., 1e-14),
                [false; 2],
                Some(1e-6),
                None,
            )
            .unwrap();
        assert!(!thin.curve_types.is_empty());
        assert!(thin
            .curve_types
            .iter()
            .all(|kind| *kind == TsectCurveType::Touching));
        // A non-finite upper boundary prevents the section's curve solver from building
        // its cache. Both surface orders must defer to the general intersector.
        let plane_domain = Extent2d::from_bounds(-1., 0., 1., f64::NAN);
        for (first, first_domain, second, second_domain) in [
            (&loft, &domain, &plane, &plane_domain),
            (&plane, &plane_domain, &loft, &domain),
        ] {
            let section = first
                .global_surface_intersect(
                    &k,
                    first_domain,
                    second,
                    second_domain,
                    [false; 2],
                    Some(1e-6),
                    None,
                )
                .unwrap();
            let general = base_global_surface_intersect(
                &k,
                first,
                first_domain,
                second,
                second_domain,
                [false; 2],
                Some(1e-6),
                None,
            )
            .unwrap();
            assert!(general.curve_types.contains(&TsectCurveType::Crossing));
            assert_eq!(section.curve_types, general.curve_types);
        }
    }

    fn skewed_bilinear(domain: Extent2d, shear: f64) -> BSplineSurface {
        let dx = 40.0 * shear;
        let mut surface = BSplineSurface::create_bilinear_surface(
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(dx, 40.0, 0.0),
            Vec3::new(2.0 + dx, 40.0, 0.0),
        )
        .unwrap();
        surface.reparameterize(&domain).unwrap();
        surface
    }

    fn rect() -> Plane {
        let mut p = Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-5.0, -3.0, 5.0, 3.0),
        );
        p.make_nurb().unwrap();
        p
    }

    fn dom() -> Extent2d {
        Extent2d::from_bounds(-5.0, -3.0, 5.0, 3.0)
    }

    #[test]
    fn offset_moves_along_normal() {
        let k = &Kernel::default();
        let p = rect().create_offset_surface(k, 2.0).unwrap();
        assert_eq!(p.position().origin(), Vec3::new(0.0, 0.0, 2.0));
        assert_eq!(p.step_uv_domain(), dom());
    }

    #[test]
    fn transform_rejects_anisotropic_scale() {
        let k = &Kernel::default();
        let mut p = rect();
        let e = p
            .transform(k, &Axis2Placement::IDENTITY, Some(Vec3::new(2.0, 1.0, 1.0)))
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::ScaleNotUniform));
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        // a uniform zero scale collapses the plane: the caller's scale too, not a defect
        let e = rect()
            .transform(k, &Axis2Placement::IDENTITY, Some(Vec3::ZERO))
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::ScaleNotUniform));
        assert!(!e.is_defect());
        // a uniform scale that takes the tangents below the surface's derivative limit (the
        // evaluation's error is the cause) or past the largest square leaves a plane the
        // planarity test cannot measure: degenerate, not a defect
        for factor in [1e-13, 1e-9, 1e-200, 1e200] {
            let e = rect()
                .transform(
                    k,
                    &Axis2Placement::IDENTITY,
                    Some(Vec3::new(factor, factor, factor)),
                )
                .unwrap_err();
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR), "{factor:e}");
            assert_eq!(
                e.surface_failure(),
                Some(&SurfaceFailure::PlaneTangentUnmeasurable),
                "{factor:e}: {e:?}"
            );
            // the evaluation's refusal of tangents below the derivative limit is the cause;
            // tangents of 1e-9 evaluate but their normal's square is below the kernel's zero
            // squared, and huge ones evaluate with squares that overflow
            assert_eq!(e.cause().is_some(), factor < 1e-10, "{factor:e}: {e:?}");
            assert_eq!(e.kind(), crate::error::ErrorKind::Degenerate, "{factor:e}");
            assert!(!e.is_defect(), "{factor:e}");
        }
        // tangents of 1e-5, whose normal's square is 1e-20, still scale
        let mut q = rect();
        q.transform(
            k,
            &Axis2Placement::IDENTITY,
            Some(Vec3::new(1e-5, 1e-5, 1e-5)),
        )
        .unwrap();
        let mut q = rect();
        q.transform(k, &Axis2Placement::IDENTITY, Some(Vec3::new(2.0, 2.0, 2.0)))
            .unwrap();
        let o = q.evaluate_point(Point2::new(5.0, 3.0));
        assert!((o - Vec3::new(10.0, 6.0, 0.0)).length() < 1e-12);
    }

    #[test]
    fn trim_with_domain_checks_containment() {
        let mut p = rect();
        let e = p
            .trim_with_domain(&Extent2d::from_bounds(-6.0, 0.0, 1.0, 1.0))
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::TrimDomainOutside)
        );
        p.trim_with_domain(&Extent2d::from_bounds(-1.0, 0.0, 1.0, 1.0))
            .unwrap();
        assert_eq!(
            p.step_uv_domain(),
            Extent2d::from_bounds(-1.0, 0.0, 1.0, 1.0)
        );
    }

    #[test]
    fn recognises_bilinear_plane() {
        let k = &Kernel::default();
        let s = BSplineSurface::create_bilinear_surface(
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(2.0, 3.0, 0.0),
        )
        .unwrap();
        let p = Plane::is_nurb_surface_plane(k, &s, 1.0).unwrap().unwrap();
        assert!(p.base().gw_nurb().is_some());
        let twisted = BSplineSurface::create_bilinear_surface(
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(2.0, 3.0, 1.0),
        )
        .unwrap();
        assert!(Plane::is_nurb_surface_plane(k, &twisted, 1.0)
            .unwrap()
            .is_none());
    }

    #[test]
    fn plane_origin_after_axes_is_domain_local() {
        const SHEAR: f64 = 3.2e-8;
        let k = Kernel::default();
        let domain_cases = [
            Extent2d::from_bounds(2.0, 4.0, 3.0, 5.0),
            Extent2d::from_bounds(2.0, -5.0, 3.0, -4.0),
        ];

        for domain in domain_cases {
            let surface = skewed_bilinear(domain, SHEAR);
            assert_eq!(surface.natural_uv_domain(), domain);
            let lower_uv = domain.min();
            let upper_uv = domain.max();
            let expected_lower = surface.evaluate_point(lower_uv).unwrap();

            let plane = Plane::is_nurb_surface_plane(&k, &surface, 1.0)
                .unwrap()
                .unwrap();
            assert_eq!(plane.natural_uv_domain(), domain);
            assert_eq!(plane.step_uv_domain(), domain);
            assert!((plane.uv_scale().x - 2.0).abs() < 1.0e-12);
            assert!((plane.uv_scale().y - 40.0).abs() < 1.0e-12);
            // Upstream's corner was `-v_min * 40 * SHEAR` off along X (5.12e-6 and
            // -6.4e-6 here); along the final axes the lower corner is on the surface.
            assert!(plane.evaluate_point(lower_uv).distance(expected_lower) < 1.0e-10);
            assert!(plane
                .position()
                .x_axis()
                .is_perpendicular_to(plane.position().y_axis(), 1.0e-10));
            assert!((plane.position().x_axis().length() - 1.0).abs() < 1.0e-12);
            assert!((plane.position().y_axis().length() - 1.0).abs() < 1.0e-12);

            // The upper corner is off by the patch's own span times the shear, the
            // limit of an orthogonal plane on a sheared parameterisation.
            let expected_upper = surface.evaluate_point(upper_uv).unwrap();
            let upper_residual = plane.evaluate_point(upper_uv) - expected_upper;
            assert!((upper_residual.x + 40.0 * SHEAR).abs() < 1.0e-12);
            assert!(upper_residual.y.abs() < 1.0e-12);
        }

        // With a zero minimum the origin is the surface's (0, 0) point.
        let zero_domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let surface = skewed_bilinear(zero_domain, SHEAR);
        let plane = Plane::is_nurb_surface_plane(&k, &surface, 1.0)
            .unwrap()
            .unwrap();
        let corner = surface.evaluate_point(zero_domain.min()).unwrap();
        assert!(plane.position().origin().distance(corner) < 1.0e-12);

        // An already orthogonal frame reproduces the surface at both corners.
        let orthogonal_domain = Extent2d::from_bounds(2.0, 4.0, 3.0, 5.0);
        let orthogonal = skewed_bilinear(orthogonal_domain, 0.0);
        let plane = Plane::is_nurb_surface_plane(&k, &orthogonal, 1.0)
            .unwrap()
            .unwrap();
        for uv in [orthogonal_domain.min(), orthogonal_domain.max()] {
            let expected = orthogonal.evaluate_point(uv).unwrap();
            assert!(plane.evaluate_point(uv).distance(expected) < 1.0e-12);
        }
    }

    #[test]
    fn plane_plane_intersections() {
        let k = &Kernel::default();
        let a = Plane::from_normal(Vec3::ZERO, Vec3::Z);
        let b = Plane::from_normal(Vec3::new(1.0, 0.0, 0.0), Vec3::X);
        let d = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let (more, x, warning) = a.intersect_with_plane(k, &d, &b, &d, None).unwrap();
        assert_eq!(warning, None);
        assert!(!more);
        assert_eq!(x.curves_3d.len(), 1);
        assert_eq!(x.curve_types, vec![TsectCurveType::Crossing]);
        assert!(x.surface1_uv_curves.iter().all(Option::is_none));

        // bounded crossing
        let mut c = Plane::new(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::Y,
            Vec3::Z,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-4.0, -2.0, 4.0, 2.0),
        );
        c.make_nurb().unwrap();
        let (_, x, _) = rect()
            .intersect_with_plane(k, &dom(), &c, &c.step_uv_domain(), None)
            .unwrap();
        assert_eq!(x.curves_3d.len(), 1);

        // coincident planes need the general intersector, parallel ones give nothing
        let (more, x, _) = rect()
            .intersect_with_plane(k, &dom(), &rect(), &dom(), None)
            .unwrap();
        assert!(more && x.curves_3d.is_empty());
        let r = rect();
        let (more, _, _) = r.intersect_with_plane(k, &dom(), &r, &dom(), None).unwrap();
        assert!(!more);
    }

    /// The plane/plane intersection's near-singular warning (upstream `SM_ERR_WARNING`)
    /// comes back with the result, and a caller that stops on it
    /// (`GlobalSurfaceIntersect`, the fillet's planar case, which ignores the error)
    /// gets the status it got before.
    #[test]
    fn issue_15020_the_near_singular_warning_reaches_the_callers_that_stop_on_it() {
        let e = stop_on_warning((
            false,
            SurfaceIntersection::default(),
            Some(PlaneIntersectWarning::NearlySingular),
        ))
        .unwrap_err();
        assert_eq!(e.sm_status(), Some(SM_ERR_WARNING));
        assert_eq!(e.upstream_status(), Some(SM_ERR_WARNING));
        assert_eq!(e.operation(), OP_PP);
        assert_eq!(e.entity(), None);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::PlanesLineNearlySingular)
        );
        assert!(e.is_status_answer());
        assert!(ignored(Err::<(), _>(e)).unwrap().is_none());

        // without a warning the result passes through
        let k = &Kernel::default();
        let a = Plane::from_normal(Vec3::ZERO, Vec3::Z);
        let b = Plane::from_normal(Vec3::new(1.0, 0.0, 0.0), Vec3::X);
        let d = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let r = a.intersect_with_plane(k, &d, &b, &d, None).unwrap();
        assert_eq!(r.2, None);
        let (more, x) = stop_on_warning(r).unwrap();
        assert!(!more);
        assert_eq!(x.curves_3d.len(), 1);
    }

    #[test]
    fn clipping_preserves_a_large_arc_on_a_short_parameter_interval() {
        let k = Kernel::default();
        let interval = Extent1d::from_min_max(0.999_999_999_998_075_2, 1.0);
        let mut arc = Ellipse::new_circle(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent1d::from_min_max(0.0, 90.0),
            2.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        arc.edit_parameterization(&k, &interval, true, None)
            .unwrap();
        let curve = Curve::from(arc);
        let output = rect()
            .trim_curve_to_plane_domain(&k, &dom(), &curve, 1e-6)
            .unwrap();
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].natural_interval(), interval);
        for t in [interval.min(), interval.mid(), interval.max()] {
            assert_eq!(
                output[0].evaluate_point(&k, t).unwrap(),
                curve.evaluate_point(&k, t).unwrap()
            );
        }
        assert!(!output[0].is_degenerate(&k, 1e-6, None).unwrap());
    }

    #[test]
    fn clipping_keeps_the_size_of_signed_analytic_geometry() {
        let k = Kernel::default();
        let plane = rect();
        for sign in [-1.0, 1.0] {
            let circle = Curve::from(
                Ellipse::new_circle(
                    &k,
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    Extent1d::from_min_max(0.0, 360.0),
                    sign * 2.0,
                    &EllipseOptions::default(),
                )
                .unwrap(),
            );
            let line = Curve::from(Line::bounded(
                Vec3::ZERO,
                Vec3::X,
                &Extent1d::from_min_max(-1.0, 1.0),
                &BoundedLineOptions {
                    scale: sign * 2.0,
                    ..BoundedLineOptions::default()
                },
            ));
            for curve in [line, circle] {
                let result = plane
                    .trim_curve_to_plane_domain(&k, &dom(), &curve, 1e-6)
                    .unwrap();
                assert_eq!(result.len(), 1);
                let interval = result[0].natural_interval();
                let a = result[0].evaluate_point(&k, interval.min()).unwrap();
                let b = result[0].evaluate_point(&k, interval.mid()).unwrap();
                assert!(a.distance(b) > 1.0, "the signed curve retains its extent");
            }
        }
    }

    #[test]
    fn clipping_retains_a_curve_at_the_extent_rounding_boundary() {
        let k = Kernel::default();
        let tolerance = 0.91;
        // The computed line extent is below 0.91. Its exact extent from the f64
        // inputs exceeds 0.91, so the curve must stay when the bound is uncertain.
        let line = Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::X,
            &Extent1d::from_min_max(-0.3, 0.4),
            &BoundedLineOptions {
                scale: 1.3,
                ..BoundedLineOptions::default()
            },
        ));
        let circle = Curve::from(
            Ellipse::new_circle(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                tolerance / 2.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        for curve in [line, circle] {
            let output = rect()
                .trim_curve_to_plane_domain(&k, &dom(), &curve, tolerance)
                .unwrap();
            assert_eq!(output.len(), 1);
            assert!(matches!(
                output[0].kind(),
                CurveKind::Line(_) | CurveKind::Ellipse(_)
            ));
        }
    }

    #[test]
    fn zero_tolerance_trim_keeps_only_the_in_domain_arcs() {
        // #32305: a radius-4 circle about the origin crosses v = ±3 four times. At zero
        // tolerance the trim kept the whole circle, up to 1.0 outside the domain. It must
        // keep the arcs inside (the right one split at the circle's seam, at (4, 0)), as a
        // trim at a small positive tolerance does.
        let k = Kernel::default();
        let circle = Curve::from(
            Ellipse::new_circle(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                4.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let pieces = rect()
            .trim_curve_to_plane_domain(&k, &dom(), &circle, 0.0)
            .unwrap();
        let reference = rect()
            .trim_curve_to_plane_domain(&k, &dom(), &circle, 1e-9)
            .unwrap();
        assert_eq!(
            pieces.len(),
            3,
            "the left arc and the right arc in two at the seam"
        );
        assert_eq!(pieces.len(), reference.len());
        for (piece, at_tol) in pieces.iter().zip(&reference) {
            let (a, b) = (piece.natural_interval(), at_tol.natural_interval());
            assert!((a.min() - b.min()).abs() < 1e-9 && (a.max() - b.max()).abs() < 1e-9);
        }
        for piece in &pieces {
            let ivl = piece.natural_interval();
            for i in 0..=64 {
                let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 64.0;
                let p = piece.evaluate_point(&k, t).unwrap();
                assert!(p.y.abs() <= 3.0 + 1e-9, "piece leaves the domain at {p:?}");
            }
        }
    }

    /// #33610: a circle tangent to a side of the domain from outside meets the domain in its
    /// tangent point only, a touch; one tangent from inside stays whole, and one clear of the
    /// domain gives nothing.
    #[test]
    fn a_circle_grazing_a_side_from_outside_is_a_touch() {
        let k = Kernel::default();
        let circle = |centre: Vec3, radius: f64| {
            Curve::from(
                Ellipse::new_circle(
                    &k,
                    centre,
                    Vec3::X,
                    Vec3::Y,
                    Extent1d::from_min_max(0.0, 360.0),
                    radius,
                    &EllipseOptions::default(),
                )
                .unwrap(),
            )
        };
        let tolerance = 1e-6;
        for (centre, touch) in [
            (Vec3::new(6.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0)),
            (Vec3::new(-6.0, 1.0, 0.0), Vec3::new(-5.0, 1.0, 0.0)),
            (Vec3::new(2.0, 4.0, 0.0), Vec3::new(2.0, 3.0, 0.0)),
            (Vec3::new(-1.0, -4.0, 0.0), Vec3::new(-1.0, -3.0, 0.0)),
        ] {
            let pieces = rect()
                .trim_curve_to_plane_domain(&k, &dom(), &circle(centre, 1.0), tolerance)
                .unwrap();
            assert_eq!(pieces.len(), 1, "{centre:?}");
            let ivl = pieces[0].natural_interval();
            for t in [ivl.min(), ivl.mid(), ivl.max()] {
                let p = pieces[0].evaluate_point(&k, t).unwrap();
                assert!(p.distance(touch) < tolerance, "{centre:?}: {p:?}");
            }
        }
        // tangent to a side at the domain's corner, crossing the other side there: one touch
        let corner = rect()
            .trim_curve_to_plane_domain(
                &k,
                &dom(),
                &circle(Vec3::new(-5.0, 4.0, 0.0), 1.0),
                tolerance,
            )
            .unwrap();
        assert_eq!(corner.len(), 1, "a touch at the corner, once");
        let ivl = corner[0].natural_interval();
        assert!(
            corner[0]
                .evaluate_point(&k, ivl.mid())
                .unwrap()
                .distance(Vec3::new(-5.0, 3.0, 0.0))
                < tolerance
        );
        // tangent to both long sides from inside: the whole circle
        let inside = rect()
            .trim_curve_to_plane_domain(&k, &dom(), &circle(Vec3::ZERO, 3.0), tolerance)
            .unwrap();
        assert_eq!(inside.len(), 1);
        assert!(!inside[0].is_degenerate(&k, tolerance, None).unwrap());
        // clear of the domain: nothing
        let clear = rect()
            .trim_curve_to_plane_domain(
                &k,
                &dom(),
                &circle(Vec3::new(7.0, 0.0, 0.0), 1.0),
                tolerance,
            )
            .unwrap();
        assert!(clear.is_empty());
    }

    /// #33610: a unit circle clipped to x = [0, 2], y = [-1, 1] is tangent to the top and
    /// bottom sides at (0, ±1), where it crosses the left side. Those grazes are the ends
    /// of the two kept arcs, so no point curve is made there: two arcs and nothing else.
    #[test]
    fn a_graze_at_a_kept_arc_end_is_no_touch() {
        let k = Kernel::default();
        let circle = Curve::from(
            Ellipse::new_circle(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                1.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let tolerance = 1e-6;
        let domain = Extent2d::from_bounds(0.0, -1.0, 2.0, 1.0);
        let plane = rect();
        for (name, pieces) in [
            (
                "trim",
                plane
                    .trim_curve_to_plane_domain(&k, &domain, &circle, tolerance)
                    .unwrap(),
            ),
            (
                "joined",
                plane
                    .trim_curve_to_plane_domain_joined(&k, &domain, &circle, tolerance)
                    .unwrap(),
            ),
        ] {
            assert_eq!(pieces.len(), 2, "{name}: the two arcs only");
            for piece in &pieces {
                assert!(
                    !piece.is_degenerate(&k, tolerance, None).unwrap(),
                    "{name}: a point curve on a kept arc's end"
                );
                let ivl = piece.natural_interval();
                let mid = piece.evaluate_point(&k, ivl.mid()).unwrap();
                assert!(mid.x > 0.5, "{name}: {mid:?} is on the kept side");
            }
        }
    }

    /// #33610: the decision behind `a_graze_at_a_kept_arc_end_is_no_touch`, which depends
    /// there on where the solver's graze root rounds: a graze on a kept stretch's end, or
    /// within the tolerance of it, is on the output already; one on an earlier touch too;
    /// one clear of both is a new touch.
    #[test]
    fn a_graze_on_a_kept_end_or_a_touch_lies_on_the_output() {
        let tol = 1e-6;
        let top = Vec3::new(0.0, 1.0, 0.0);
        let bottom = Vec3::new(0.0, -1.0, 0.0);
        let kept_ends = [
            Vec3::new(1.0, 0.0, 0.0),
            top,
            bottom,
            Vec3::new(1.0, 0.0, 0.0),
        ];
        assert!(graze_lies_on_output(top, &[], &kept_ends, tol));
        assert!(graze_lies_on_output(
            Vec3::new(0.5e-6, -1.0, 0.0),
            &[],
            &kept_ends,
            tol
        ));
        assert!(graze_lies_on_output(bottom, &[bottom], &[], tol));
        assert!(!graze_lies_on_output(
            Vec3::new(5.0, 0.0, 0.0),
            &[top],
            &kept_ends,
            tol
        ));
        assert!(!graze_lies_on_output(top, &[], &[], tol));
    }

    #[test]
    fn clipped_sub_tolerance_tails_are_point_contacts() {
        let k = Kernel::default();
        let plane = rect();
        let tolerance = 1e-6;
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Vec3::new(-10.0, 0.0, 0.0),
                Vec3::new(-5.0 + 1e-10, 0.0, 0.0),
                None,
            )
            .unwrap(),
        );
        let arc = Curve::from(
            Ellipse::new_circle(
                &k,
                Vec3::new(-5.0, 0.0, 0.0),
                -Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 90.0 + 1e-8),
                2.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        for curve in [line, arc] {
            let contacts = plane
                .trim_curve_to_plane_domain(&k, &dom(), &curve, tolerance)
                .unwrap();
            assert_eq!(contacts.len(), 1, "keep the boundary contact");
            let contact = &contacts[0];
            let interval = contact.natural_interval();
            let start = contact.evaluate_point(&k, interval.min()).unwrap();
            let end = contact.evaluate_point(&k, interval.max()).unwrap();
            assert_eq!(start, end, "a contact has no edge extent");
            assert!((start.x + 5.0).abs() < tolerance);
            assert_eq!(
                contact
                    .evaluate(&k, interval.evaluate(0.5), 1, false, false)
                    .unwrap()[1],
                Vec3::ZERO
            );
        }

        // Endpoint coincidence alone does not make a contact: retain the full
        // circle inside the rectangle, including its nonzero tangent.
        let circle = Curve::from(
            Ellipse::new_circle(
                &k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(0.0, 360.0),
                2.0,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        let curves = plane
            .trim_curve_to_plane_domain(&k, &dom(), &circle, tolerance)
            .unwrap();
        assert_eq!(curves.len(), 1);
        assert!(!curves[0].is_degenerate(&k, tolerance, None).unwrap());
    }

    #[test]
    fn trims_curves_lines_and_ellipses() {
        let k = Kernel::default();
        let p = rect();
        let seg = Curve::from(
            Line::create_line_segment(
                3,
                Vec3::new(-10.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                None,
            )
            .unwrap(),
        );
        let cs = p
            .trim_curve_to_plane_domain(&k, &dom(), &seg, 1e-6)
            .unwrap();
        assert_eq!(cs.len(), 1);

        let (c, found) = p
            .make_new_plane_line(
                &dom(),
                Vec3::new(-10.0, 1.0, 0.0),
                Vec3::new(10.0, 1.0, 0.0),
                1e-6,
            )
            .unwrap();
        assert!(found && c.is_some());
        let (c, found) = p
            .make_new_plane_line(
                &dom(),
                Vec3::new(6.0, 1.0, 0.0),
                Vec3::new(8.0, 1.0, 0.0),
                1e-6,
            )
            .unwrap();
        assert!(!found && c.is_none());

        let full = Extent1d::from_min_max(0.0, 360.0);
        let inside = p
            .make_new_plane_ellipse(
                &k,
                &dom(),
                Vec3::ZERO,
                2.0,
                1.0,
                Vec3::X,
                Vec3::Y,
                &full,
                1e-6,
            )
            .unwrap();
        assert_eq!(inside.len(), 1);
        let crossing = p
            .make_new_plane_ellipse(
                &k,
                &dom(),
                Vec3::new(4.0, 0.0, 0.0),
                2.0,
                2.0,
                Vec3::X,
                Vec3::Y,
                &full,
                1e-6,
            )
            .unwrap();
        assert!(!crossing.is_empty());
        let point = p
            .make_new_plane_ellipse(
                &k,
                &dom(),
                Vec3::ZERO,
                0.0,
                0.0,
                Vec3::X,
                Vec3::Y,
                &full,
                1e-6,
            )
            .unwrap();
        assert_eq!(point.len(), 1);
    }

    /// A long ellipse (radii 100 and 1) whose major vertex is 5e-4 past the side x = 5 of
    /// the domain crosses that side twice: the cap past it is 100 - 99.9995 = 5e-4 deep,
    /// above both half the tolerance and the contact tolerance, so the section is cut at
    /// the side. A circle of the smaller radius through the same two crossings would sit
    /// only about 5e-6 past the side, which is what the cap's depth must not be taken as.
    /// The same ellipse 5e-6 past the side does touch it.
    #[test]
    fn a_long_ellipse_past_a_side_by_more_than_the_tolerance_is_cut_there() {
        let k = Kernel::default();
        let p = rect();
        let full = Extent1d::from_min_max(0.0, 360.0);
        let section = |past: f64, tol: f64, contact: f64| {
            p.make_new_plane_ellipse_in_contact(
                &k,
                &dom(),
                Vec3::new(5.0 + past - 100.0, 0.0, 0.0),
                100.0,
                1.0,
                Vec3::X,
                Vec3::Y,
                &full,
                tol,
                contact,
            )
            .unwrap()
        };
        let ends = |curves: &[Curve]| -> Vec<Point3> {
            curves
                .iter()
                .flat_map(|c| {
                    let ivl = c.natural_interval();
                    [ivl.min(), ivl.max()].map(|t| c.evaluate_point(&k, t).unwrap())
                })
                .collect()
        };
        // past by 5e-4: half the tolerance (5e-5) and the contact tolerance (1e-5) are
        // both below the cap, so the upper and the lower arc each run from the left side
        // to the right side, and nothing is kept past the right side
        for (tol, contact) in [(1e-4, 0.0), (1e-6, 1e-5)] {
            let ends = ends(&section(5e-4, tol, contact));
            let at = |x: f64| ends.iter().filter(|e| (e.x - x).abs() < 1e-9).count();
            assert_eq!(
                (ends.len(), at(-5.0), at(5.0)),
                (4, 2, 2),
                "tol {tol}, contact {contact}: {ends:?}"
            );
        }
        // past by 5e-6, under the contact tolerance: the ellipse touches the right side,
        // and the arc from the left side round the major vertex is kept whole (split at
        // the vertex, where its parameter starts)
        let ends = ends(&section(5e-6, 1e-6, 1e-5));
        let at = |x: f64| ends.iter().filter(|e| (e.x - x).abs() < 1e-9).count();
        assert_eq!(
            (ends.len(), at(-5.0), at(5.0 + 5e-6)),
            (4, 2, 2),
            "{ends:?}"
        );
    }

    /// The plane, requested domain and degree-1 B-spline of a `surface.plane_p2` golden
    /// `TrimCurve` case whose requested domain runs past the plane's own.
    fn past_own_case(
        o: [f64; 3],
        x: [f64; 3],
        y: [f64; 3],
        scale: [f64; 2],
        own: [f64; 4],
        cpts: &[[f64; 3]],
        knots: &[f64],
    ) -> (Plane, Curve) {
        use crate::nurbs::math::CPoint;
        let v = |a: [f64; 3]| Vec3::new(a[0], a[1], a[2]);
        let mut plane = Plane::new(
            v(o),
            v(x),
            v(y),
            Vec2::new(scale[0], scale[1]),
            &Extent2d::from_bounds(own[0], own[1], own[2], own[3]),
        );
        plane.make_nurb().unwrap();
        let pw: Vec<CPoint> = cpts
            .iter()
            .map(|q| CPoint::new(q[0], q[1], q[2], 1.0))
            .collect();
        let curve =
            BSplineCurve::from_data(3, pw.len() - 1, knots.len() - 1, 1, &pw, knots).unwrap();
        (plane, Curve::from(curve))
    }

    /// Trims `curve` to `dom` and checks the pieces against the requested domain clamped
    /// into the plane's own (where the boundary lines run): sampled along each piece,
    /// every point projects within `slack_uv` of that region; the pieces' intervals are
    /// in order and disjoint; and every curve sample more than `slack_uv` inside the
    /// region is in a piece. Returns the pieces' intervals.
    fn trim_keeps_exactly_the_region(
        plane: &Plane,
        dom: Extent2d,
        curve: &Curve,
        tol: f64,
        slack_uv: f64,
    ) -> Vec<[f64; 2]> {
        let k = Kernel::default();
        let own = plane.step_uv_domain();
        let region = Extent2d::from_points(own.clamp_point(dom.min()), own.clamp_point(dom.max()));
        let depth = |q: Point3| {
            let uv = plane.project_point_to_uv_domain(q);
            (uv.x - region.min().x)
                .min(region.max().x - uv.x)
                .min(uv.y - region.min().y)
                .min(region.max().y - uv.y)
        };
        let pieces = plane
            .trim_curve_to_plane_domain(&k, &dom, curve, tol)
            .unwrap();
        let ivls: Vec<[f64; 2]> = pieces
            .iter()
            .map(|p| [p.natural_interval().min(), p.natural_interval().max()])
            .collect();
        for (p, w) in pieces.iter().zip(&ivls) {
            for i in 0..=64 {
                let t = w[0] + (w[1] - w[0]) * f64::from(i) / 64.0;
                let q = p.evaluate_point(&k, t).unwrap();
                assert!(
                    depth(q) >= -slack_uv,
                    "{ivls:?}: t = {t} is {} outside",
                    -depth(q)
                );
            }
        }
        for pair in ivls.windows(2) {
            assert!(pair[0][1] <= pair[1][0], "overlapping pieces {ivls:?}");
        }
        let ivl = curve.natural_interval();
        for i in 0..=4096 {
            let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 4096.0;
            if depth(curve.evaluate_point(&k, t).unwrap()) > slack_uv {
                assert!(
                    ivls.iter().any(|w| w[0] <= t && t <= w[1]),
                    "t = {t} dropped: {ivls:?}"
                );
            }
        }
        ivls
    }

    #[test]
    fn issue_32270_a_trim_past_the_planes_domain_keeps_only_the_stretch_inside_it() {
        // `surface.plane_p2` gen0099: the plane's own domain ends at u = 1.6009, the
        // requested one at u = 2.1008. The curve crosses the clamped side at t = 0.43215
        // and its end, 0.93 past that side, was kept (classified against the request).
        let (plane, curve) = past_own_case(
            [-4.0, -0.5294544605043185, 7.5717618940076825],
            [1.0, 0.0, 0.0],
            [0.0, -0.7532335190079053, -0.657753195235848],
            [1.7423625996674648, 1.127066941561294],
            [
                -3.9215573627500717,
                6.090965504666794,
                1.6008288487933848,
                14.031358999986777,
            ],
            &[
                [
                    -2.7668224029283373,
                    -11.194707213013476,
                    -1.7415571484063044,
                ],
                [-0.9664805643209382, -6.9629744784989, 1.9537586564150198],
                [
                    -0.2785182034896212,
                    -12.071663349435132,
                    -2.5073498093234203,
                ],
            ],
            &[0.0, 0.0, 0.5, 1.0, 1.0],
        );
        let dom = Extent2d::from_bounds(
            -4.921557362750072,
            6.090965504666794,
            2.100828848793385,
            14.031358999986777,
        );
        // 1e-6 in 3D is under 1e-6 in u and v (both scales exceed 1)
        let ivls = trim_keeps_exactly_the_region(&plane, dom, &curve, 1e-6, 1e-6);
        assert_eq!(ivls.len(), 1, "{ivls:?}");
        assert!(
            (ivls[0][1] - 0.432_153_128_968_631_84).abs() < 1e-9,
            "{ivls:?}"
        );
    }

    #[test]
    fn issue_32270_a_plane_narrower_than_the_tolerance_reports_a_stretch_once() {
        // `surface.plane_p2` gen0045: the plane is a strip 1e-9 wide in u, the request
        // 1.5 wide. The curve runs to and fro along the strip within the tolerance of
        // both its long sides, whose coincident ranges overlap: the trim gave
        // [0.2162, 0.8717] twice and [0.2162, 0.8] once.
        let (plane, curve) = past_own_case(
            [-7.673284185446436, 1.0, 2.361333337460863],
            [
                -0.07558446526557686,
                -0.8076566983543954,
                0.5847885482922812,
            ],
            [
                0.9683111759836065,
                -0.1994511698872656,
                -0.15030867338861664,
            ],
            [1.0, 1.0],
            [9.040643442796586, 1.0, 9.040643443796586, 4.417901219996068],
            &[
                [-2.7699011566722875, -7.452478802139559, 6.780985387333013],
                [-4.00268792035274, -7.198551378187589, 6.972347985877828],
                [-4.940740262817355, -7.005332873898697, 7.117959651496452],
                [-4.236744701117591, -7.150340740014963, 7.008680070429417],
                [-4.653831587659791, -7.06442985809462, 7.073423490119097],
                [-3.049650923383421, -7.394856396415257, 6.824410286807627],
            ],
            &[0.0, 0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.0],
        );
        let dom =
            Extent2d::from_bounds(8.040643442796586, 1.0, 9.540643443796586, 4.417901219996068);
        // the strip is narrower than the tolerance: a piece lies within it to 1e-6
        let ivls = trim_keeps_exactly_the_region(&plane, dom, &curve, 1e-6, 1e-6);
        assert!(!ivls.is_empty());
    }

    #[test]
    fn reads_binary_plane() {
        let mut bytes = Vec::new();
        for x in [
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -5.0, -3.0, 5.0, 3.0, 1.0, 1.0,
        ] {
            bytes.extend_from_slice(&f64::to_ne_bytes(x));
        }
        for n in [1_i64, 1] {
            bytes.extend_from_slice(&n.to_ne_bytes());
        }
        for p in [1_i16, 1, 0] {
            bytes.extend_from_slice(&p.to_ne_bytes());
        }
        for x in [
            -5.0, -3.0, 0.0, -5.0, 3.0, 0.0, 5.0, -3.0, 0.0, 5.0, 3.0, 0.0, -5.0, -5.0, 5.0, 5.0,
            -3.0, -3.0, 3.0, 3.0,
        ] {
            bytes.extend_from_slice(&f64::to_ne_bytes(x));
        }
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes.clone(), FileType::Binary);
        let p = Plane::read_from_db(&mut db, 30).unwrap();
        assert_eq!(p.step_uv_domain(), dom());
        let mut db = DatabaseReader::new();
        db.open_for_read(bytes[..100].to_vec(), FileType::Binary);
        assert!(Plane::read_from_db(&mut db, 30).is_err());
    }

    /// The plane's failures keep the operation, status and entity of the bare `Upstream`
    /// statuses they replace (a sample); their class is the cause's.
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 3] = [
            (
                OP_XFORM,
                SurfaceFailure::ScaleNotUniform,
                crate::error::SM_ERR,
                ErrorKind::InvalidInput,
            ),
            (
                OP_PP,
                SurfaceFailure::PlanesLineNearlySingular,
                SM_ERR_WARNING,
                ErrorKind::Failed,
            ),
            (
                OP_TRIM,
                SurfaceFailure::TrimDomainOutside,
                crate::error::SM_ERR,
                ErrorKind::OutsideDomain,
            ),
        ];
        for (operation, failure, code, kind) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
