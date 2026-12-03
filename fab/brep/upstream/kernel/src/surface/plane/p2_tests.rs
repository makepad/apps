
    use super::*;
    use crate::error::SM_ERR_WARNING;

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
