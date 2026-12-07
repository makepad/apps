
    use super::*;
    use crate::math::det;

    #[test]
    fn bounded_native_proposals_cannot_certify_a_missed_peak() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NativeSurface;
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        // x(u)=120*u^2*(1-u)^2*(u-.5)^2. Every coarse grid and hint
        // seed is zero with zero gradient, but x(.25)=135/512 > 0.
        let rows = [0.0, 0.0, 2.0, -3.0, 2.0, 0.0, 0.0]
            .into_iter()
            .map(|x| vec![CPoint::new(x, 0.0, 0.0, 1.0); 2])
            .collect();
        let spline = BSplineSurface::from_nurb(
            NativeSurface::new(
                rows,
                6,
                1,
                [vec![0.0; 7], vec![1.0; 7]].concat(),
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        );
        let net = Nurbs::of(&spline).unwrap();
        let surface = Surface::from(spline);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let hint = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(0.5, 1.0, 0.0),
            )
            .unwrap(),
        );
        let proposals =
            native_uv_proposals(&k, &surface, &net, &domain, Vec3::ZERO, Vec3::Z, &[hint]).unwrap();
        assert!(!proposals.is_empty());
        let witness = surface.evaluate_point(&k, Vec2::new(0.25, 0.5)).unwrap().x;
        assert_eq!(witness, 135.0 / 512.0);
        for (uv, _) in proposals {
            let own = value_at(&net, uv, Vec3::ZERO, Vec3::Z).unwrap();
            assert!(own.hi < witness);
            assert!(!maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, Vec3::Z, own.hi).unwrap());
        }
    }

    #[test]
    fn bounded_proposals_preserve_a_512_cell_affine_definition() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NativeSurface;
        use crate::surface::surface::Surface;
        let rows = (0..=32)
            .map(|x| {
                (0..=16)
                    .map(|y| CPoint::new(f64::from(x), f64::from(y), 0.0, 1.0))
                    .collect()
            })
            .collect();
        let knots = |n| {
            std::iter::once(0.0)
                .chain((0..=n).map(f64::from))
                .chain(std::iter::once(f64::from(n)))
                .collect()
        };
        let spline = BSplineSurface::from_nurb(
            NativeSurface::new(rows, 1, 1, knots(32), knots(16)).unwrap(),
            false,
        );
        let net = Nurbs::of(&spline).unwrap();
        let surface = Surface::from(spline);
        let k = Kernel::default();
        let domain = Extent2d::from_bounds(0.0, 0.0, 32.0, 16.0);
        let proposals =
            native_uv_proposals(&k, &surface, &net, &domain, Vec3::ZERO, Vec3::Z, &[]).unwrap();
        assert!(proposals.len() <= 4096);
        let &(uv, value) = proposals.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert_eq!(uv, Vec2::new(32.0, 16.0));
        assert_eq!(value, 1280.0_f64.sqrt());
        let own = value_at(&net, uv, Vec3::ZERO, Vec3::Z).unwrap();
        assert!(maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, Vec3::Z, own.hi).unwrap());
    }

    fn hidden_peak() -> Nurbs {
        // S(u,v)=(4u(1-u),4v(1-v),0): all four corners project to
        // the origin, but the interior reaches (1,1,0).
        let mut pw = Vec::new();
        for x in [0.0, 2.0, 0.0] {
            for y in [0.0, 2.0, 0.0] {
                pw.extend([x, y, 0.0, 1.0]);
            }
        }
        Nurbs {
            p: 2,
            q: 2,
            nu: 3,
            nv: 3,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            pw,
        }
    }

    #[test]
    fn upper_domain_jump_is_not_omitted_from_whole_face_proof() {
        let mut pw = Vec::new();
        for x in [0.0, 1.0, 100.0, 100.0] {
            for _ in 0..2 {
                pw.extend([x, 0.0, 0.0, 1.0]);
            }
        }
        let net = Nurbs {
            p: 1,
            q: 1,
            nu: 4,
            nv: 2,
            u: vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        let normal = Vec3::new(0.0, 0.0, 1.0);
        let endpoint = value_at(&net, Vec2::new(0.5, 0.5), Vec3::ZERO, normal).unwrap();
        assert!(endpoint.lo > 2.0);
        // The left patch's closed limit is only 1, but u=.5 itself is 100.
        assert!(!maximum_is_bounded(
            &Kernel::default(),
            &net,
            &Extent2d::from_bounds(0.0, 0.0, 0.5, 1.0),
            Vec3::ZERO,
            normal,
            2.0
        )
        .unwrap());
    }

    #[test]
    fn curved_native_edge_point_uses_only_its_default_knot_side() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NativeCurve;
        use crate::nurbs::math::CPoint;
        let controls = [100.0, 100.0, 100.0, 0.0, 0.2, 1.0]
            .map(|x| CPoint::new(x, 0.0, 0.0, 1.0))
            .to_vec();
        let curve = Curve::from(BSplineCurve::from_nurb(
            NativeCurve::new(
                controls,
                2,
                vec![0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        let normal = Vec3::new(0.0, 0.0, 1.0);
        let point = curve_point_enclosure(&curve, 0.5, Vec3::ZERO, normal).unwrap();
        assert!(point.lo <= 0.0 && point.hi < 1.0);
        let end = curve_point_enclosure(&curve, 1.0, Vec3::ZERO, normal).unwrap();
        assert!(end.lo <= 1.0 && end.hi >= 1.0 && end.hi < 2.0);
    }

    #[test]
    fn projected_native_refinement_removes_small_normal_candidate_deficit() {
        use crate::surface::sphere::{Sphere, SphereOptions};
        use crate::surface::surface::Surface;
        let k = Kernel::default();
        let mut sphere = Sphere::new(
            &k,
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent2d::from_bounds(0.0, -60.0, 360.0, 60.0),
            0.5,
            SphereOptions::default(),
        )
        .unwrap();
        sphere.make_nurb(&k).unwrap();
        let surface = Surface::from(sphere);
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let angle = 45.0_f64.to_radians();
        let normal = Vec3::new(det::sin(angle), 0.0, det::cos(angle)) * 0.001;
        let point = Vec3::new(0.2, 0.3, 2.0);
        let expected = 0.5 * normal.length_squared()
            + normal
                .cross(point - Vec3::new(0.0, 0.0, -1.0))
                .cross(normal)
                .length();
        let net = Nurbs::of(
            &crate::blend::fillet_section::station::as_b_spline(&k, &surface)
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        // Actual prior PointFace candidate, approximately 110 own-enclosure
        // widths below the closed-form projected sphere maximum.
        let before = Vec2::new(0.9641190747292663, 0.13249057300975678);
        assert!(value_at(&net, before, point, normal).unwrap().hi < expected);
        let after = refine_uv(&k, &surface, &domain, point, normal, before).unwrap();
        assert!(domain.contains_point(after, 0.0));
        let bound = value_at(&net, after, point, normal).unwrap();
        assert!(
            bound.lo <= expected && expected <= bound.hi,
            "refined={after:?}, own={bound:?}, expected={expected:.17e}"
        );
    }

    #[test]
    fn point_enclosure_excludes_an_unrelated_discontinuous_knot_limit() {
        // Left patch is x=100; native right patch starts at x=0 and grows to 1.
        // A box hull at u=.5 would incorrectly grant the returned point 100
        // units of "rounding" and certify it over the whole right patch.
        let mut pw = Vec::new();
        for x in [100.0, 100.0, 0.0, 1.0] {
            for _ in 0..2 {
                pw.extend([x, 0.0, 0.0, 1.0]);
            }
        }
        let net = Nurbs {
            p: 1,
            q: 1,
            nu: 4,
            nv: 2,
            u: vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        };
        let normal = Vec3::new(0.0, 0.0, 1.0);
        let value = value_at(&net, Vec2::new(0.5, 0.5), Vec3::ZERO, normal).unwrap();
        assert!(value.lo <= 0.0 && value.hi < 1.0);
        assert!(!maximum_is_bounded(
            &Kernel::default(),
            &net,
            &Extent2d::from_bounds(0.5, 0.0, 1.0, 1.0),
            Vec3::ZERO,
            normal,
            value.hi,
        )
        .unwrap());
        let end = value_at(&net, Vec2::new(1.0, 0.5), Vec3::ZERO, normal).unwrap();
        assert!(end.lo <= 1.0 && end.hi >= 1.0 && end.hi < 2.0);
    }

    #[test]
    fn maximum_uses_only_candidate_point_enclosure() {
        let k = Kernel::default();
        let net = hidden_peak();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let normal = Vec3::new(0.0, 0.0, 1.0);
        let value = value_at(&net, Vec2::new(0.5, 0.5), Vec3::ZERO, normal).unwrap();
        let upper = value.hi;
        assert!(maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, normal, upper,).unwrap());
        assert!(!maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, normal, 1.0,).unwrap());
    }

    #[test]
    fn analytic_trim_proof_uses_exact_members_not_a_stale_net_or_rounded_endpoints() {
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::geom::extent1d::Extent1d;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let y = 1e16;
        let corners = [
            Vec2::new(0.0, y),
            Vec2::new(1.0, y),
            Vec2::new(1.0, y + 2.0),
            Vec2::new(0.0, y + 2.0),
        ];
        let base =
            BSplineCurve::create_line_segment(2, Vec3::new(0.0, y, 0.0), Vec3::new(1.0, y, 0.0))
                .unwrap();
        let line = |dy| {
            Curve::from(Line::from_parts(
                base.clone(),
                Vec3::new(0.0, y, 0.0),
                Vec3::new(1.0, dy, 0.0),
                Extent1d::from_min_max(0.0, 1.0),
                1.0,
                false,
            ))
        };
        assert_eq!(
            rectangle_segment_ends(&line(0.0), &corners),
            Some((corners[0], corners[1]))
        );
        let tilted = line(0.25);
        assert_eq!(tilted.evaluate_point(&Kernel::default(), 1.0).unwrap().y, y);
        assert!(rectangle_segment_ends(&tilted, &corners).is_none());
    }

    #[test]
    fn almost_rectangular_trims_do_not_prove_feasibility() {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::topology::face::p1::OrientedTrimBoundary;
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let boundary = |inset| {
            let corners = [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(1.0 - inset, 1.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ];
            OrientedTrimBoundary {
                edgeuses: Vec::new(),
                loops: vec![4],
                curves: corners
                    .iter()
                    .zip(corners.iter().cycle().skip(1))
                    .map(|(&a, &b)| {
                        Curve::from(BSplineCurve::create_line_segment(2, a, b).unwrap())
                    })
                    .collect(),
            }
        };
        assert!(boundary_is_rectangle(&boundary(0.0), &domain));
        assert!(!boundary_is_rectangle(&boundary(1e-12), &domain));
        let mut disconnected = boundary(0.0);
        disconnected.curves.swap(1, 2);
        assert!(!boundary_is_rectangle(&disconnected, &domain));
        let mut duplicate = boundary(0.0);
        duplicate.curves[3] = duplicate.curves[2].clone();
        assert!(!boundary_is_rectangle(&duplicate, &domain));
    }

    #[test]
    fn a_missed_interior_maximum_cannot_be_certified() {
        let k = Kernel::default();
        let net = hidden_peak();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let normal = Vec3::new(0.0, 0.0, 1.0);
        assert!(!maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, normal, 1.0).unwrap());
        assert!(
            maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, normal, 2.0_f64.sqrt() + 1e-6,)
                .unwrap()
        );
    }

    #[test]
    fn non_unit_projection_is_bounded_in_the_requested_metric() {
        let k = Kernel::default();
        let net = hidden_peak();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let normal = Vec3::new(0.0, 0.0, 2.0);
        assert!(!maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, normal, 2.0).unwrap());
        assert!(maximum_is_bounded(
            &k,
            &net,
            &domain,
            Vec3::ZERO,
            normal,
            4.0 * 2.0_f64.sqrt() + 1e-6,
        )
        .unwrap());
    }

    #[test]
    fn exact_zero_projection_succeeds_but_invalid_bounds_refuse() {
        let k = Kernel::default();
        let net = hidden_peak();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // N=0 makes every homogeneous projected numerator identically zero.
        // Unlike the former mean-value arithmetic floor, the residual proves
        // this exact identity without adding any candidate or caller allowance.
        assert!(maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, Vec3::ZERO, 0.0).unwrap());
        for invalid_upper in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(
                !maximum_is_bounded(&k, &net, &domain, Vec3::ZERO, Vec3::ZERO, invalid_upper)
                    .unwrap()
            );
        }
        assert!(!maximum_is_bounded(
            &k,
            &net,
            &domain,
            Vec3::new(f64::NAN, 0.0, 0.0),
            Vec3::ZERO,
            0.0
        )
        .unwrap());
        let invalid = Extent2d::from_bounds(0.0, 0.0, f64::INFINITY, 1.0);
        assert!(!maximum_is_bounded(
            &k,
            &net,
            &invalid,
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            2.0,
        )
        .unwrap());
    }

    #[test]
    fn cancellation_is_not_reported_as_an_unproved_bound() {
        let token = crate::kernel::CancelToken::default();
        token.cancel();
        let k = Kernel {
            cancel: Some(token),
            ..Kernel::default()
        };
        let result = maximum_is_bounded(
            &k,
            &hidden_peak(),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            2.0,
        );
        assert!(matches!(result, Err(SolidError::Cancelled { .. })));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
