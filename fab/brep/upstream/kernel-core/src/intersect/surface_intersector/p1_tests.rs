
    use super::*;
    use crate::error::SM_ERR_NULL_POINTER;
    use crate::surface::plane::Plane;

    fn plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::new(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    /// fork bcc6f01 (`sm_ComputeCurveType`, "normals that cannot be evaluated show no
    /// tangency"): the first UV curve cannot be evaluated at any parameter, so no point of
    /// the curve shows how the surfaces meet. Upstream reads its unset point and goes on
    /// to compare normals there; the port keeps the crossing type, as the fork does
    /// (#21636: the label that claims no contact).
    #[test]
    fn compute_curve_type_without_a_uv_point_is_crossing() {
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let s2 = plane([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let bad = Curve::from(crate::curve::offset_curve::OffsetCurve::empty());
        let uv2 = Curve::from(
            crate::curve::line::Line::create_line_segment(
                2,
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                None,
            )
            .unwrap(),
        );
        let k = Kernel::default();
        let r = compute_curve_type(&k, &s1, &s2, &bad, &uv2);
        assert_eq!(r.unwrap(), TsectCurveType::Crossing);
    }

    /// A degree 1 B-spline on `[0, 1]^2` in the plane `z = 0` whose first u span
    /// `[0, 0.5]` collapses to the origin (its four control points are the origin) and
    /// whose second span is the triangle from the origin to the edge `x = 1`,
    /// `-1 <= y <= 1`: normal `+z` on the triangle and, as a limit, on the collapsed
    /// span, where the curvatures are undefined.
    fn collapsed_patch() -> Surface {
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };
        let o = Point3::new(0.0, 0.0, 0.0);
        let pts = [
            o,
            o,
            o,
            o,
            Point3::new(1.0, -1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        ];
        Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 1,
                control_points: &pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 1, 2],
                v_multiplicities: &[2, 2],
                u_knots: &[0.0, 0.5, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        )
    }

    fn uv_line(from: [f64; 2], to: [f64; 2]) -> Curve {
        Curve::from(
            crate::curve::line::Line::create_line_segment(
                2,
                Vec3::new(from[0], from[1], 0.0),
                Vec3::new(to[0], to[1], 0.0),
                None,
            )
            .unwrap(),
        )
    }

    /// #21636: a curve on a degenerate NURBS patch and the plane `z = 0` that holds it,
    /// with its midpoint on the patch's collapsed span: the patch's normal there is the
    /// limit `+z`, parallel to the plane's, but its curvatures are undefined (a singular
    /// point), which refused the whole intersection. The two surfaces coincide: both are
    /// flat with normal `+z` on the rest of the curve, so the curve is coincident (both
    /// umbilical with zero curvatures).
    #[test]
    fn compute_curve_type_judges_a_curve_with_a_singular_midpoint_elsewhere() {
        let k = Kernel::default();
        let patch = collapsed_patch();
        let flat = plane([0.0, -0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        // u from 0 to 0.9 at v = 0.5: the midpoint u = 0.45 is on the collapsed span
        let uv1 = uv_line([0.0, 0.5], [0.9, 0.5]);
        // the curve's image, the segment from the origin to (0.8, 0, 0), on the plane
        let uv2 = uv_line([0.0, 0.5], [0.8, 0.5]);
        let mid = Point2::new(0.45, 0.5);
        let at_mid = surface_evaluate_normal(&k, &patch, mid).unwrap();
        assert!((at_mid.z - 1.0).abs() < 1e-12, "{at_mid:?}");
        assert!(surface_evaluate_geometric(&k, &patch, mid).is_err());
        let r = compute_curve_type(&k, &patch, &flat, &uv1, &uv2);
        assert_eq!(r.unwrap(), TsectCurveType::Coincident);
        // the surfaces taken the other way round
        let r = compute_curve_type(&k, &flat, &patch, &uv2, &uv1);
        assert_eq!(r.unwrap(), TsectCurveType::Coincident);
    }

    /// #21636: a curve that lies on the patch's collapsed span from end to end has
    /// normals parallel to the plane's everywhere and curvatures nowhere: the normals show
    /// the tangency and nothing shows a coincidence, so it is tangent, not a refusal.
    #[test]
    fn compute_curve_type_with_parallel_normals_and_no_curvatures_is_tangent() {
        let k = Kernel::default();
        let patch = collapsed_patch();
        let flat = plane([0.0, -0.5, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let uv1 = uv_line([0.05, 0.2], [0.45, 0.8]);
        // the curve's image is the origin; the plane's normal is +z everywhere
        let uv2 = uv_line([0.0, 0.5], [0.8, 0.5]);
        let r = compute_curve_type(&k, &patch, &flat, &uv1, &uv2);
        assert_eq!(r.unwrap(), TsectCurveType::Tangent);
    }

    /// #21996 review: only a singular point's missing curvatures leave the label to another
    /// point of the curve; any other refusal to give them (a procedural sweep refusing its
    /// second partials at a regular point) is named, not read as a tangency.
    #[test]
    fn only_a_singular_points_missing_curvatures_are_passed_over() {
        let op = "test";
        let singular = SolidError::surface(op, SurfaceFailure::SingularPoint);
        assert!(unless_singular(Err(singular)).unwrap().is_none());
        let other = SolidError::surface(
            op,
            SurfaceFailure::Defect {
                why: "no second partials",
            },
        );
        let e = unless_singular(Err(other)).unwrap_err();
        assert!(
            matches!(e.surface_failure(), Some(SurfaceFailure::Defect { .. })),
            "{e}"
        );
        let cancelled = SolidError::cancelled(op);
        assert!(unless_singular(Err(cancelled)).unwrap_err().is_cancelled());
    }

    /// `m_apUserPointer` follows copies and assignment, and compares by identity.
    #[test]
    fn user_pointers_follow_copies() {
        let held = UserSurface(std::sync::Arc::new(plane(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        )));
        let mut a = TsectPnt::new();
        assert_eq!(a.user_pointer, [None, None]);
        a.user_pointer = [Some(held.clone()), None];
        let copied = a.clone();
        assert_eq!(copied.user_pointer, a.user_pointer);
        let mut assigned = TsectPnt::zeroed();
        assigned.assign(&a);
        assert_eq!(assigned.user_pointer, a.user_pointer);
        let other = UserSurface(std::sync::Arc::new((*held.0).clone()));
        assert_ne!(Some(other), a.user_pointer[0]);
    }

    #[test]
    fn default_point() {
        let p = TsectPnt::new();
        assert_eq!(p.point_type, IntersectionPointType::Unknown);
        assert!(!p.is_bounded());
        assert_eq!(p.crv_pos(), Vec3::UNDEF);
    }

    #[test]
    fn assign_skips_unused_entries() {
        let mut a = TsectPnt::new();
        let mut b = TsectPnt::new();
        b.surface_pv[0][1][2] = Vec3::new(1.0, 2.0, 3.0);
        b.surface_pv[0][2][2] = Vec3::new(0.0, 0.0, 1.0);
        a.assign(&b);
        assert_eq!(a.surface_pv[0][1][2], Vec3::UNDEF);
        assert_eq!(a.surface_pv[0][2][2], Vec3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn construct_two_planes() {
        let k = &Kernel::default();
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let s2 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si = SurfaceIntersector::new(k, &s1, &d, &s2, &d, false).unwrap();
        assert!(!si.doing_self_intersection);
        assert!(!si.closed_u[0] && !si.closed_v[1]);
        let expect = (2.0f64.sqrt() / 2.0 * 2.0) / 1000.0;
        assert!((si.this_approx_tol_3d - expect).abs() < 1e-15);
        assert_eq!(si.compute_step_size(0.0), 100.0 * si.this_approx_tol_3d);
        assert_eq!(si.compute_step_size(0.5), 0.5);
        let same = SurfaceIntersector::new(k, &s1, &d, &s1, &d, false).unwrap();
        assert!(same.doing_self_intersection);
    }

    /// The default tolerances of `s1` over `d1` with `s2` over `d2`, in both orders.
    fn default_tolerances(
        k: &Kernel,
        (s1, d1): (&Surface, &Extent2d),
        (s2, d2): (&Surface, &Extent2d),
    ) -> [f64; 2] {
        let tol = |a, da, b, db| {
            SurfaceIntersector::new(k, a, da, b, db, false)
                .unwrap()
                .this_approx_tol_3d
        };
        [tol(s1, d1, s2, d2), tol(s2, d2, s1, d1)]
    }

    fn assert_near(got: [f64; 2], want: f64) {
        for t in got {
            assert!((t - want).abs() <= 1e-12 * want, "{got:?}, want {want}");
        }
    }

    fn frame(
        o: [f64; 3],
        x: [f64; 3],
        y: [f64; 3],
    ) -> crate::geom::axis2_placement::Axis2Placement {
        let mut f = crate::geom::axis2_placement::Axis2Placement::default();
        f.set_canonical(
            Vec3::from_array(o),
            Vec3::from_array(x),
            Vec3::from_array(y),
        )
        .unwrap();
        f
    }

    /// The plane through `o` spanned by `x` and `y` over its natural domain,
    /// `[-1234567, 1234567]^2`.
    fn infinite_plane(o: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Surface {
        Surface::from(Plane::create_canonical(&frame(o, x, y)).unwrap())
    }

    fn horizontal_plane(z: f64) -> Surface {
        infinite_plane([0.0, 0.0, z], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    }

    /// The cone with no height of base radius `2 s` at `(1, 2, 3) s` and semi-angle
    /// `semi_angle_deg`: its base circle is its cross-section at height 0.
    fn unbounded_cone(k: &Kernel, s: f64, semi_angle_deg: f64, swap_uv: bool) -> Surface {
        Surface::from(
            crate::surface::cone::Cone::create_canonical_with_semi_angle(
                k,
                &frame([s, 2.0 * s, 3.0 * s], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                2.0 * s,
                semi_angle_deg,
                None,
                swap_uv,
                false,
            )
            .unwrap(),
        )
    }

    /// The extrusion along z of the profile from (0, 0, 0) to (3, 0, 0) (a cubic Bezier
    /// with evenly spaced control points, so `x = 3u`), over `[-1234567, 1234567]` in v.
    fn extrusion(k: &Kernel) -> Surface {
        let profile: Vec<Point3> = (0..4).map(|i| Vec3::new(f64::from(i), 0.0, 0.0)).collect();
        let profile = Curve::from(crate::primitive::api_curves::create_curve(&profile).unwrap());
        Surface::from(
            crate::surface::surf_of_extrusion::SurfOfExtrusion::create_canonical(
                k,
                profile,
                Vec3::new(0.0, 0.0, 1.0),
            )
            .unwrap(),
        )
    }

    /// tangency-labs/solidcraft#17720: two planes over their natural domains have no
    /// scale (both ranges unbounded), so the default falls back to the smaller size,
    /// `2 sqrt(2) 1234567 / 1000 = 3491.9`, upstream's value, in either order.
    #[test]
    fn two_infinite_planes_keep_the_size_default() {
        let k = &Kernel::default();
        let a = horizontal_plane(0.0);
        let b = infinite_plane([5.0, -1.0, 2.0], [0.0, 0.6, 0.8], [1.0, 0.0, 0.0]);
        let (da, db) = (
            a.natural_uv_domain_with_nurb(k).unwrap(),
            b.natural_uv_domain_with_nurb(k).unwrap(),
        );
        let got = default_tolerances(k, (&a, &da), (&b, &db));
        assert_near(got, 2.0 * 2.0f64.sqrt() * INFINITE_PARAMETER / 1000.0);
    }

    /// tangency-labs/solidcraft#17720: a cone with no height runs over `[apex, 1234567]`
    /// in v (`[-1234567, apex]` for a negative semi-angle, WR-713), unbounded, so its
    /// scale is its cross-section at height 0, the base circle, `4 r` along its u range.
    /// Against a plane over its natural domain (no scale) the default is `4 r / 1000` in
    /// either order, and it scales with the model.
    #[test]
    fn an_unbounded_cone_scales_by_its_base_circle() {
        let k = Kernel::default();
        for s in [1.0, 10.0] {
            for semi_angle in [30.0, -30.0] {
                let cone = unbounded_cone(&k, s, semi_angle, false);
                let dc = cone.natural_uv_domain_with_nurb(&k).unwrap();
                assert!(dc.v_max() - dc.v_min() >= INFINITE_PARAMETER, "{dc:?}");
                let plane = horizontal_plane(7.0 * s);
                let dp = plane.natural_uv_domain_with_nurb(&k).unwrap();
                let got = default_tolerances(&k, (&cone, &dc), (&plane, &dp));
                assert_near(got, 4.0 * 2.0 * s / 1000.0);
            }
        }
    }

    /// tangency-labs/solidcraft#17720: swapped, the cone's unbounded range is u, and its
    /// scale is taken along v at the u nearest 0: the same default as unswapped.
    #[test]
    fn a_swapped_cone_scales_as_the_unswapped_one() {
        let k = &Kernel::default();
        let plane = horizontal_plane(0.0);
        let dp = plane.natural_uv_domain_with_nurb(k).unwrap();
        let tol = |swap| {
            let cone = unbounded_cone(k, 1.0, 30.0, swap);
            let dc = cone.natural_uv_domain_with_nurb(k).unwrap();
            let long_u = dc.u_max() - dc.u_min() >= INFINITE_PARAMETER;
            assert_eq!(long_u, swap, "{dc:?}");
            default_tolerances(k, (&cone, &dc), (&plane, &dp))
        };
        let unswapped = tol(false);
        assert_near(unswapped, 8.0 / 1000.0);
        assert_near(tol(true), unswapped[0]);
    }

    /// tangency-labs/solidcraft#17720: an extrusion's scale is its profile (length 3)
    /// whenever its sweep range is unbounded, `[-1234567, 1234567]` or the half-infinite
    /// `[0, 1234567]`. A range one shorter is bounded, and the scale is then the size
    /// along the diagonal, `2 sqrt(1.5^2 + 617283^2)`: the default jumps by about 4e5 at
    /// that cut, which this rule inherits from upstream's `INFINITE_PARAMETER` (a limit,
    /// not a fix).
    #[test]
    fn an_extrusion_scales_by_its_profile_over_an_unbounded_sweep() {
        let k = &Kernel::default();
        let e = extrusion(k);
        let plane = horizontal_plane(2.0);
        let dp = plane.natural_uv_domain_with_nurb(k).unwrap();
        let natural = e.natural_uv_domain_with_nurb(k).unwrap();
        let (u0, u1) = (natural.u_min(), natural.u_max());
        for d in [
            natural,
            Extent2d::from_bounds(u0, 0.0, u1, INFINITE_PARAMETER),
        ] {
            assert_near(default_tolerances(k, (&e, &d), (&plane, &dp)), 3.0 / 1000.0);
        }
        let short = Extent2d::from_bounds(u0, 0.0, u1, INFINITE_PARAMETER - 1.0);
        let half = 0.5 * (INFINITE_PARAMETER - 1.0);
        let diagonal = 2.0 * (1.5f64 * 1.5 + half * half).sqrt();
        assert_near(
            default_tolerances(k, (&e, &short), (&plane, &dp)),
            diagonal / 1000.0,
        );
    }

    /// tangency-labs/solidcraft#17720: a surface counts for the default only over a domain
    /// of positive area and where all its evaluations succeed; otherwise the other surface
    /// decides, in either order. Here the unit plane (size `sqrt 2`) over the inside-out
    /// extent, and a STEP surface with no base surface (every evaluation `InvalidInput`),
    /// leave the cone's `8 / 1000`.
    #[test]
    fn a_surface_that_cannot_be_measured_leaves_the_other_one() {
        let k = &Kernel::default();
        let cone = unbounded_cone(k, 1.0, 30.0, false);
        let dc = cone.natural_uv_domain_with_nurb(k).unwrap();
        let unit = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let measured = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert_near(
            default_tolerances(k, (&unit, &measured), (&cone, &dc)),
            2.0f64.sqrt() / 1000.0,
        );
        assert_near(
            default_tolerances(k, (&unit, &Extent2d::new()), (&cone, &dc)),
            8.0 / 1000.0,
        );
        let empty = Surface::from(crate::surface::surface::StepSurface::empty());
        assert!(empty.evaluate_point(k, Point2::new(0.5, 0.5)).is_err());
        assert_near(
            default_tolerances(k, (&empty, &measured), (&cone, &dc)),
            8.0 / 1000.0,
        );
    }

    #[test]
    fn lists_and_reverse() {
        let k = &Kernel::default();
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &s1, &d, &s1, &d, false).unwrap();
        let mut ids = Vec::new();
        for i in 0..3 {
            let mut p = TsectPnt::new();
            p.curve_parameter = f64::from(i) * 2.0;
            p.curve_pv[1] = Vec3::new(1.0, 0.0, 0.0);
            p.uv_curve_pv = [[Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)]; 2];
            ids.push(si.alloc_point(p));
        }
        for &id in &ids {
            si.add_point_to_curve(id).unwrap();
        }
        assert!(si.add_point_to_curve(ids[0]).is_err());
        si.reverse_curve_direction().unwrap();
        assert_eq!(si.curve_points(), &[ids[2], ids[1], ids[0]]);
        assert_eq!(si.point(ids[2]).unwrap().curve_parameter, 0.0);
        assert_eq!(si.point(ids[0]).unwrap().curve_parameter, 4.0);
        assert_eq!(
            si.point(ids[0]).unwrap().crv_deriv(),
            Vec3::new(-1.0, 0.0, 0.0)
        );
    }

    /// #18488: a corner's mark stays on the point that starts the span after it, which is
    /// the other point of the pair once the curve runs the other way (a trace back).
    #[test]
    fn reverse_moves_the_corner_mark() {
        let k = &Kernel::default();
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &s1, &d, &s1, &d, false).unwrap();
        let ids: Vec<TsectId> = [0.0, 2.0, 2.0, 4.0]
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let mut p = TsectPnt::new();
                p.curve_parameter = t;
                p.corner = i == 2;
                si.alloc_point(p)
            })
            .collect();
        for &id in &ids {
            si.add_point_to_curve(id).unwrap();
        }
        let marks = |si: &SurfaceIntersector<'_>| -> Vec<bool> {
            si.curve_points()
                .iter()
                .map(|&id| si.point(id).unwrap().corner)
                .collect()
        };
        let params = |si: &SurfaceIntersector<'_>| -> Vec<f64> {
            si.curve_points()
                .iter()
                .map(|&id| si.point(id).unwrap().curve_parameter)
                .collect()
        };
        si.reverse_curve_direction().unwrap();
        assert_eq!(si.curve_points(), &[ids[3], ids[2], ids[1], ids[0]]);
        assert_eq!(marks(&si), [false, false, true, false]);
        assert_eq!(params(&si), [0.0, 2.0, 2.0, 4.0]);
        si.reverse_curve_direction().unwrap();
        assert_eq!(si.curve_points(), ids.as_slice());
        assert_eq!(marks(&si), [false, false, true, false]);
    }

    #[test]
    fn empty_reverse_is_null_pointer() {
        use crate::error::SM_ERR;
        let k = &Kernel::default();
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si = SurfaceIntersector::new(k, &s1, &d, &s1, &d, false).unwrap();
        let e = si.reverse_curve_direction().unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::NoCurveToReverse)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(1006));
        assert!(!e.is_defect());
        // the basic intersector's unimplemented delta step answers SM_ERR, unsupported
        let e = si.compute_point_values_delta().unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::DeltaStepUnsupported)
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert!(!e.is_defect());
        // a singular or tangent point is refused by name, keeping SM_ERR
        let e = si
            .compute_singularity_point([Point2::new(0.0, 0.0); 2], TsectId(0), None)
            .unwrap_err();
        assert_eq!(e.intersect_failure(), Some(&IntersectFailure::Tangent));
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        assert!(!e.is_defect());
    }

    /// WR-51: `IsPointOnStartPoint` compares each distance with the tolerance, so it
    /// accepts a point within a real distance of `tol` of a start point on both
    /// surfaces, and refuses one between `tol` and `sqrt(tol)` (which the
    /// pinned C++ accepted, comparing the squared distance with the tolerance itself).
    #[test]
    fn is_point_on_start_point_accepts_a_real_distance() {
        // A 0.1-sized plane, so the intersector's own tolerance
        // (|P(min) P(mid)| + |P(mid) P(max)|) / 1000 is about 1.4e-4.
        let s1 = Surface::from(Plane::new(
            Vec3::from_array([0.0; 3]),
            Vec3::from_array([1.0, 0.0, 0.0]),
            Vec3::from_array([0.0, 1.0, 0.0]),
            Vec2::new(0.1, 0.1),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // The intersector's own tolerance: (|P(min) P(mid)| + |P(mid) P(max)|) / 1000.
        let tol = 2.0 * 0.05 * 2.0f64.sqrt() / 1000.0;
        let k = Kernel::default();
        let mut si = SurfaceIntersector::new(&k, &s1, &dom, &s1, &dom, false).unwrap();
        assert!((si.this_approx_tol_3d - tol).abs() < 1e-15);

        let mut start = TsectPnt::new();
        *start.srf_pos_mut(SrfIndex::First) = Vec3::new(0.0, 0.0, 0.0);
        *start.srf_pos_mut(SrfIndex::Second) = Vec3::new(0.0, 0.0, 0.0);
        let start_id = si.alloc_point(start);
        si.start_points.push(start_id);
        let starts = si.start_points().to_vec();
        let at = |d0: f64, d1: f64| {
            let mut p = TsectPnt::new();
            *p.srf_pos_mut(SrfIndex::First) = Vec3::new(d0, 0.0, 0.0);
            *p.srf_pos_mut(SrfIndex::Second) = Vec3::new(0.0, d1, 0.0);
            p
        };

        // 1e-3 from the start point on both surfaces: the squared distance 1e-6 is
        // below the tolerance (the pinned test accepted it), but the real distance
        // 1e-3 is above it, so it is refused.
        let off = 1.0e-3;
        assert!(!si
            .is_point_on_start_point(&at(off, off), &starts, None)
            .unwrap());
        // Both surface comparisons count: either one alone at `off` refuses.
        assert!(!si
            .is_point_on_start_point(&at(off, 0.0), &starts, None)
            .unwrap());
        assert!(!si
            .is_point_on_start_point(&at(0.0, off), &starts, None)
            .unwrap());
        // Just inside and just outside the real distance `tol` on both surfaces.
        let inside = at(0.99 * tol, 0.99 * tol);
        assert!(si.is_point_on_start_point(&inside, &starts, None).unwrap());
        assert!(!si
            .is_point_on_start_point(&at(1.01 * tol, 1.01 * tol), &starts, None)
            .unwrap());
        // A point on the start point is accepted, unless that start point is skipped.
        assert!(si
            .is_point_on_start_point(&at(0.0, 0.0), &starts, None)
            .unwrap());
        assert!(!si
            .is_point_on_start_point(&at(0.0, 0.0), &starts, Some(0))
            .unwrap());
    }

    #[test]
    fn flush_needs_knots() {
        let mut curves = Vec::new();
        flush_crv(3, &[], &[], &mut curves).unwrap();
        assert!(curves.is_empty());
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
        ];
        flush_crv(3, &pts, &[0.0, 1.0], &mut curves).unwrap();
        assert_eq!(curves.len(), 1);
    }

    /// `WR-52` (`SmSurfaceIntersector.cpp:7376`): when `pCurve->IsDegenerate()` holds
    /// and `pCurve->EvaluatePoint` fails, pinned C++ returns the non-zero `SmStatus`
    /// from `SmBoolean` as `TRUE` (`Ok(true)`); the port propagates `Err`.
    #[test]
    fn wr52_is_point_on_curve_degenerate_eval_failure() {
        use crate::curve::ellipse::Ellipse;
        use crate::curve::offset_curve::OffsetCurve;
        use crate::error::SM_ERR;

        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let s2 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);

        let k_fix = Kernel::default();
        let si = SurfaceIntersector::new(&k_fix, &s1, &dom, &s2, &dom, false).unwrap();

        let far = Vec3::new(100.0, 100.0, 100.0);

        // 1. Degenerate `Ellipse` without NURB: `IsDegenerate` is `true` (zero radii),
        //    `EvaluatePoint` fails with `SM_ERR` (1001).
        let bad_ellipse = Curve::from(Ellipse::empty(3));
        assert!(bad_ellipse.is_degenerate(&k_fix, EFF_ZERO, None).unwrap());
        let err = si
            .is_point_on_curve(&k_fix, far, core::slice::from_ref(&bad_ellipse), None)
            .unwrap_err();
        assert_eq!(err.sm_status(), Some(SM_ERR), "{err:?}");

        // Skipping index 0 bypasses the broken curve.
        assert_eq!(
            si.is_point_on_curve(&k_fix, far, core::slice::from_ref(&bad_ellipse), Some(0)),
            Ok(false)
        );

        // 2. Empty `OffsetCurve`: `EvaluatePoint` fails with `SM_ERR_NULL_POINTER` (1006),
        //    so `IsDegenerate` is `false` (the fork shows nothing it could not evaluate,
        //    tangency-labs/smlib 8311f8e; upstream read the unset points as one point)
        let bad_offset = Curve::from(OffsetCurve::empty());
        assert!(!bad_offset.is_degenerate(&k_fix, EFF_ZERO, None).unwrap());
        let err = si
            .is_point_on_curve(&k_fix, far, core::slice::from_ref(&bad_offset), None)
            .unwrap_err();
        assert_eq!(err.sm_status(), Some(SM_ERR_NULL_POINTER), "{err:?}");
    }

    /// `WR-52` (`SmSurfaceIntersector.cpp:7391`): when `pCurve->IsDegenerate()` is
    /// `false` and `pCurve->DropPoint` fails, pinned C++ returns `TRUE` (`Ok(true)`);
    /// the port propagates `Err`.
    #[test]
    fn wr52_is_point_on_curve_nondegenerate_drop_failure() {
        use crate::curve::ellipse::Ellipse;
        use crate::curve::line::Line;

        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let s2 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);

        let k_fix = Kernel::default();
        let si = SurfaceIntersector::new(&k_fix, &s1, &dom, &s2, &dom, false).unwrap();

        // Non-degenerate `Ellipse` (`r = 1`, `[0, 90]` deg) without NURB or polar
        // conversion table: `IsDegenerate` is `false`, and `DropPoint` fails in global
        // point solve cache setup with `SM_ERR_NULL_POINTER` (1006).
        let mut e = Ellipse::empty(3);
        e.set_radius(1.0);
        e.set_step_interval(Extent1d::from_min_max(0.0, 90.0));
        let bad_nondegen = Curve::from(e);
        assert!(!bad_nondegen.is_degenerate(&k_fix, EFF_ZERO, None).unwrap());

        let far = Vec3::new(100.0, 100.0, 100.0);
        let err = si
            .is_point_on_curve(&k_fix, far, core::slice::from_ref(&bad_nondegen), None)
            .unwrap_err();
        assert_eq!(err.sm_status(), Some(SM_ERR_NULL_POINTER), "{err:?}");

        let mut caches_fix = DropPointCaches::default();
        let cached_err = si
            .is_point_on_curve_cached(
                &k_fix,
                far,
                core::slice::from_ref(&bad_nondegen),
                None,
                &mut caches_fix,
            )
            .unwrap_err();
        assert_eq!(
            cached_err.sm_status(),
            Some(SM_ERR_NULL_POINTER),
            "{cached_err:?}"
        );

        // An earlier matching curve short-circuits to `Ok(true)`; a
        // non-matching curve advances to the broken curve and exposes the failure.
        let valid_line = Curve::from(
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), None)
                .unwrap(),
        );
        let curves = [valid_line, bad_nondegen];
        let on_line = Vec3::new(0.5, 0.0, 0.0);
        assert_eq!(
            si.is_point_on_curve(&k_fix, on_line, &curves, None),
            Ok(true)
        );
        let slice_err = si
            .is_point_on_curve(&k_fix, far, &curves, None)
            .unwrap_err();
        assert_eq!(
            slice_err.sm_status(),
            Some(SM_ERR_NULL_POINTER),
            "{slice_err:?}"
        );
    }

    /// `WR-52`: valid degenerate curves, valid non-degenerate curves, and traced
    /// Hermite spans (`is_point_on_tsect_curve`, `SmSurfaceIntersector.cpp:4195`) give
    /// the same answers as upstream for both on-curve and off-curve points.
    #[test]
    fn wr52_valid_curves_and_tsect_span_parity() {
        use crate::curve::line::Line;

        fn span_point(t: f64, pos: Vec3, deriv: Vec3, uv: Vec2) -> TsectPnt {
            let mut p = TsectPnt::new();
            p.curve_parameter = t;
            p.tangent_plane_angle_rad = 0.0;
            p.curve_pv = [pos, deriv];
            p.uv_curve_pv = [[uv, Vec2::new(1.0, 0.0)], [uv, Vec2::new(1.0, 0.0)]];
            p
        }

        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let s1 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let s2 = plane([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);

        let degen_pos = Vec3::new(0.25, 0.0, 0.0);
        let degen_bspline =
            Curve::from(BSplineCurve::create_degenerate_curve(3, degen_pos).unwrap());
        let degen_hermite = Curve::from(HermiteCurve::new(
            degen_pos,
            Vec3::ZERO,
            degen_pos,
            Vec3::ZERO,
            3,
        ));
        let valid_line = Curve::from(
            Line::create_line_segment(3, Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), None)
                .unwrap(),
        );

        let prev = span_point(
            0.0,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec2::new(0.0, 0.0),
        );
        let next = span_point(
            1.0,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec2::new(1.0, 0.0),
        );
        let end_back = span_point(
            1.0,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec2::new(1.0, 0.0),
        );
        let end_forward = span_point(
            1.0,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec2::new(1.0, 0.0),
        );
        let interior = span_point(
            0.5,
            Vec3::new(0.5, 0.2, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec2::new(0.5, 0.0),
        );
        let disjoint = span_point(
            2.0,
            Vec3::new(5.0, 5.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec2::new(5.0, 5.0),
        );

        {
            let k = Kernel::default();
            let si = SurfaceIntersector::new(&k, &s1, &dom, &s2, &dom, false).unwrap();

            for degen in [&degen_bspline, &degen_hermite] {
                assert_eq!(
                    si.is_point_on_curve(&k, degen_pos, core::slice::from_ref(degen), None),
                    Ok(true)
                );
                assert_eq!(
                    si.is_point_on_curve(
                        &k,
                        Vec3::new(10.0, 10.0, 10.0),
                        core::slice::from_ref(degen),
                        None,
                    ),
                    Ok(false)
                );
            }

            assert_eq!(
                si.is_point_on_curve(
                    &k,
                    Vec3::new(0.5, 0.0, 0.0),
                    core::slice::from_ref(&valid_line),
                    None,
                ),
                Ok(true)
            );
            assert_eq!(
                si.is_point_on_curve(
                    &k,
                    Vec3::new(0.5, 0.5, 0.0),
                    core::slice::from_ref(&valid_line),
                    None,
                ),
                Ok(false)
            );

            assert_eq!(
                is_point_on_tsect_curve(&k, &end_back, &prev, &next, 1.0e-3),
                Ok(true)
            );
            assert_eq!(
                is_point_on_tsect_curve(&k, &end_forward, &prev, &next, 1.0e-3),
                Ok(false)
            );
            assert_eq!(
                is_point_on_tsect_curve(&k, &interior, &prev, &next, 1.0e-3),
                Ok(true)
            );
            assert_eq!(
                is_point_on_tsect_curve(&k, &disjoint, &prev, &next, 1.0e-3),
                Ok(false)
            );
        }
    }

    #[test]
    fn surface_global_point_solve_accepts_face_owned_surface() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        use crate::surface::plane::Plane;

        let dom = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let mut surface = Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &dom,
        ));
        surface.set_owner(Some(ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(1),
        }));
        surface.set_owner_zone_tol_3d(Some(1e-5));

        let point = Vec3::new(1.5, -2.5, 0.0);
        for doing_boolean in [false, true] {
            let mut k = Kernel::default();
            k.context.set_doing_boolean(doing_boolean);
            let sols = surface_global_point_solve(&k, &surface, &dom, point, 1e-4)
                .expect("step-back point solve must not require SmFace");
            assert_eq!(sols.len(), 1);
            assert!((sols[0][0] - 1.5).abs() < 1e-12);
            assert!((sols[0][1] + 2.5).abs() < 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
