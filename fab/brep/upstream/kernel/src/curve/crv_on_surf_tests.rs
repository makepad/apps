
    use super::*;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;
    use crate::surface::surface::p2::MAX_GEOMETRY_NESTING;

    /// A bilinear patch over `[0, 1]^2`: `S(u, v) = (u, v, u * v)`.
    fn patch() -> BSplineSurface {
        BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 1.0),
        )
        .unwrap()
    }

    /// On a curve-bounded surface, whose generic `GetKnots` fails, the classification
    /// against the surface knot lines fails, so `GetKnots` of the curve on it returns
    /// a failing status. `FindParameterAtArcLength` and `CurveMaxDistanceBetween` pass
    /// that status on, as the fork's `SER` does, instead of using the unclassified
    /// knots (WR-663).
    #[test]
    fn a_failing_knot_status_is_passed_on_by_the_arc_length_and_max_distance() {
        use crate::geom::extent1d::Extent1d;
        use crate::surface::curve_bounded_surface::CurveBoundedSurface;
        let k = Kernel::default();
        let bounded = CurveBoundedSurface::new(patch().into(), vec![], vec![], true).unwrap();
        let c = Curve::from(CrvOnSurf::new(&k, uv(), bounded.into(), None, 3).unwrap());
        let ws = c.knots_with_status(&k, None).unwrap();
        let Err(status) = ws.status else {
            panic!("the classification succeeded: {:?}", ws.knots)
        };
        let empty = |e: &SolidError| e.to_string().contains("the knot vector is empty");
        assert!(empty(&status), "{status}");
        let arc = c.find_parameter_at_arc_length(&k, 0.0, 0.1);
        assert!(arc.as_ref().is_err_and(empty), "{:?}", arc.map(|_| ()));
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let other = c.clone();
        let maxd = c.curve_max_distance_between(&k, &ivl, &other, 0.0, 1.0, 0, None);
        assert!(maxd.as_ref().is_err_and(empty), "{:?}", maxd.map(|_| ()));
    }

    /// A 2D quadratic UV curve on `[0, 1]`.
    fn uv() -> Curve {
        let mut cur = allocate_nurb_curve(2, 2, 5).unwrap();
        let pts = [(0.1, 0.2), (0.5, 0.9), (0.9, 0.3)];
        for (p, (x, y)) in cur.cpts_mut().iter_mut().zip(pts) {
            p.x = x;
            p.y = y;
            p.z = f64::MAX;
            p.w = -f64::MAX;
        }
        cur.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        Curve::from(BSplineCurve::from_nurb(cur, 2, false))
    }

    #[test]
    fn tangent_field_exact_and_snapshot_preserve_populated_base_state() {
        use crate::curve::tangent_field::{TangentFieldCurve, TangentFieldMembers};

        let mut k = Kernel::default();
        let mut base = CrvOnSurf::new(&k, uv(), patch().into(), None, 3).unwrap();
        k.context
            .geometry_key(base.uv_curve.notify_identity_slot())
            .unwrap();
        base.owner_links = (false, true);
        base.set_breaks_cache(false, vec![0.25, 0.75]);
        let CurveKind::BSpline(approximation) = uv().kind().clone() else {
            panic!("expected B-spline");
        };
        let cache = base.approx_cache_mut();
        cache.bs_approx = Some(Box::new(approximation));
        cache.max_gap_3d = 0.125;
        cache.parametrization_matches = true;
        let members = TangentFieldMembers {
            dir_type: 1,
            start_tangent: Vec3::X,
            end_tangent: Vec3::Y,
        };
        let field = TangentFieldCurve::from_parts(base, members);
        let mut curve = Curve::new(CurveKind::TangentField(Box::new(field)));
        k.context
            .geometry_key(curve.notify_identity_slot())
            .unwrap();
        for (copy, snapshot) in [
            (curve.clone_exact_bounded(), false),
            (curve.snapshot_copy().unwrap(), true),
        ] {
            assert_eq!(
                copy.notify_key(),
                if snapshot { curve.notify_key() } else { None }
            );
            let CurveKind::TangentField(field) = copy.kind() else {
                panic!("expected tangent field")
            };
            assert_eq!(field.members(), members);
            let base = field.base();
            assert_eq!(base.uv_curve.notify_key(), None);
            assert_eq!(base.owner_links, (false, true));
            assert!(!base.need_breaks());
            assert_eq!(base.breaks(), vec![0.25, 0.75]);
            let cache = base.lock_approx_cache();
            let points = cache.bs_approx.as_ref().unwrap().control_points().unwrap();
            assert_eq!(points.len(), 3);
            assert_eq!((points[1].x, points[1].y), (0.5, 0.9));
            assert_eq!(cache.max_gap_3d, 0.125);
            assert!(cache.parametrization_matches);
        }
    }

    #[test]
    fn tangent_field_exact_copies_share_the_plane_nurb_cell() {
        use crate::curve::tangent_field::{TangentFieldCurve, TangentFieldMembers};
        use crate::surface::plane::Plane;
        use crate::surface::surface::SurfaceKind;

        let k = Kernel::default();
        let base = CrvOnSurf::new(
            &k,
            uv(),
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
            Some(Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)),
            3,
        )
        .unwrap();
        let curve = Curve::new(CurveKind::TangentField(Box::new(
            TangentFieldCurve::from_parts(
                base,
                TangentFieldMembers {
                    dir_type: 1,
                    start_tangent: Vec3::X,
                    end_tangent: Vec3::Y,
                },
            ),
        )));
        let surface = |curve: &Curve| match curve.kind() {
            CurveKind::TangentField(field) => field.base().surface().clone_exact_bounded(),
            _ => panic!("expected tangent field"),
        };
        let has_nurb = |curve: &Curve| match surface(curve).kind() {
            SurfaceKind::Plane(plane) => plane.base().gw_nurb().is_some(),
            _ => panic!("expected plane"),
        };
        assert!(!has_nurb(&curve));
        let exact = curve.clone_exact_bounded();
        let snapshot = curve.snapshot_copy().unwrap();
        let ordinary = curve.clone();
        surface(&curve).natural_uv_domain_with_nurb(&k).unwrap();
        assert!(has_nurb(&curve));
        assert!(has_nurb(&exact));
        assert!(has_nurb(&snapshot));
        assert!(!has_nurb(&ordinary));
    }

    #[test]
    fn copy_rejects_overdeep_borrowed_surface_definition() {
        use crate::surface::plane::Plane;
        use crate::surface::procedural_blend::corner::{CornerDefinition, EndDefinition};

        let k = Kernel::default();
        let mut curve = CrvOnSurf::new(&k, uv(), patch().into(), None, 0).unwrap();
        let mut surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        for _ in 0..=MAX_GEOMETRY_NESTING {
            let mut parent = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
            parent.set_corner_definition(CornerDefinition::End(EndDefinition {
                support: Box::new(surface),
                boundary: Vec::new(),
            }));
            surface = parent;
        }
        // Deliberately bypass constructors to exercise the borrowed-child guard.
        *curve.surface = surface;
        assert!(matches!(
            curve.copy(&k),
            Err(SolidError::InvalidInput { .. })
        ));

        // Both top-level curve arenas must be checked before a B-rep copies its
        // geometry or invokes an edit. These are synthetic guard fixtures.
        for uv_root in [false, true] {
            let mut brep = crate::topology::Brep::new();
            let curve = Curve::from(curve.clone_exact_shared());
            if uv_root {
                brep.add_edgeuse_record(crate::topology::Edgeuse {
                    uv_trim_curve: Some(curve),
                    ..Default::default()
                })
                .unwrap();
            } else {
                let a = brep.add_vertex(Vec3::ZERO).unwrap();
                let b = brep.add_vertex(Vec3::X).unwrap();
                let edge = brep.add_edge(a, b).unwrap();
                brep.edge_mut(edge).unwrap().curve = Some(curve);
            }
            let mut edited = false;
            let result = brep.with_rollback(
                |_| {
                    edited = true;
                    Ok(())
                },
                |_| true,
            );
            assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
            assert!(!edited);
            assert_eq!(brep.edges().len(), usize::from(!uv_root));
        }
    }

    #[test]
    fn shared_knots_cache_refreshes_short_records_without_sharing_clones() {
        let k = Kernel::default();
        let mut c = CrvOnSurf::new(&k, uv(), patch().into(), None, 3).unwrap();
        // Native GetKnots refreshes a loaded cache with fewer than two breaks,
        // even when its need-breaks flag says it is already computed.
        c.set_breaks_cache(false, vec![0.25]);
        let copy = c.clone();
        let before = c.breaks();
        let curve = Curve::from(c);
        let (knots, _) = curve.knots(&k, None).unwrap();
        let CurveKind::CrvOnSurf(c) = curve.kind() else {
            panic!("wrong curve kind");
        };
        assert_eq!(knots, vec![0.0, 1.0]);
        assert_eq!(c.breaks(), knots);
        assert!(!c.need_breaks());
        assert_eq!(before, vec![0.25]);
        assert_eq!(copy.breaks(), before);
        let (_, mults) = curve
            .knots(&k, Some(&Extent1d::from_raw(0.2, 0.8)))
            .unwrap();
        assert_eq!(mults, vec![4, 4]);
    }

    #[test]
    fn const_queries_keep_their_caches_on_the_curve() {
        // DropPoint and CalculateBoundingBox on `&self` keep the approximation (and
        // breaks) they make on the curve, as upstream's const queries; a later query
        // reusing them answers as one on a fresh copy.
        let k = Kernel::default();
        let c = CrvOnSurf::new(&k, uv(), patch().into(), None, 0).unwrap();
        let ivl = c.natural_interval();
        assert!(c.bs_approx().is_none());
        let point = c.evaluate_point(&k, 0.4).unwrap() + Vec3::new(0.0, 0.0, 0.25);
        let drop = |c: &CrvOnSurf| {
            c.drop_point_ref(&k, &ivl, point, None, 1e-6, None, SolverOperation::Minimize)
                .unwrap()
        };
        let fresh = drop(&c.clone());
        let first = drop(&c);
        assert!(c.bs_approx().is_some());
        assert!(!c.need_breaks());
        let gap = c.bs_approx_max_gap_3d();
        let kept = drop(&c);
        for d in [first, kept] {
            assert_eq!(d.success, fresh.success);
            assert_eq!(d.parameter.to_bits(), fresh.parameter.to_bits());
            assert_eq!(d.distance.to_bits(), fresh.distance.to_bits());
        }
        assert_eq!(c.bs_approx_max_gap_3d().to_bits(), gap.to_bits());

        let b = CrvOnSurf::new(&k, uv(), patch().into(), None, 0).unwrap();
        let req = BoundingBoxRequest::default();
        let fresh_box = b.clone().calculate_bounding_box_ref(&k, &ivl, req, false);
        let first_box = b.calculate_bounding_box_ref(&k, &ivl, req, false);
        assert!(b.bs_approx().is_some());
        let kept_box = b.calculate_bounding_box_ref(&k, &ivl, req, false);
        assert_eq!(format!("{first_box:?}"), format!("{fresh_box:?}"));
        assert_eq!(format!("{kept_box:?}"), format!("{fresh_box:?}"));
    }

    #[test]
    fn base_drop_keeps_only_the_cache_writes_of_the_taken_solver_path() {
        let k = Kernel::default();
        let mut c = CrvOnSurf::new(&k, uv(), patch().into(), None, 0).unwrap();
        let ivl = c.natural_interval();
        let point = c.evaluate_point(&k, 0.25).unwrap();
        let local = c
            .drop_point(
                &k,
                &ivl,
                point,
                None,
                1e-6,
                Some(0.25),
                SolverOperation::Minimize,
            )
            .unwrap();
        assert!(local.success);
        assert!(c.need_breaks());
        assert!(c.breaks().is_empty());

        // Normalize without a guess skips the fast Minimize/Intersect solve and
        // requests the curve cache. Its knot queries must survive the base copy.
        c.drop_point_base_preserving_breaks(
            &k,
            &ivl,
            point,
            None,
            1e-6,
            None,
            SolverOperation::Normalize,
            None,
            &mut None,
        )
        .unwrap();
        assert!(!c.need_breaks());
        assert_eq!(c.breaks(), vec![0.0, 1.0]);
    }

    #[test]
    fn the_curve_keeps_its_drop_cache_until_edited() {
        // A caller without a curve cache of its own drops through the curve's: built
        // by the first global solve, then reused, with the drops of a fresh build; a
        // copy starts without it and an edit of the curve drops it.
        let k = Kernel::default();
        let mut c = CrvOnSurf::new(&k, uv(), patch().into(), None, 0).unwrap();
        let ivl = c.natural_interval();
        let has_cache = |c: &CrvOnSurf| c.curve_cache.lock().unwrap().is_some();
        for t in [0.25, 0.6, 0.9] {
            let point = c.evaluate_point(&k, t).unwrap();
            let drop = |c: &mut CrvOnSurf| {
                c.drop_point_base_preserving_breaks(
                    &k,
                    &ivl,
                    point,
                    None,
                    1e-6,
                    None,
                    SolverOperation::Normalize,
                    None,
                    &mut None,
                )
                .unwrap()
            };
            let fresh = drop(&mut c.clone());
            let kept = drop(&mut c);
            assert!(has_cache(&c));
            assert_eq!(kept.success, fresh.success);
            assert_eq!(kept.parameter.to_bits(), fresh.parameter.to_bits());
            assert_eq!(kept.distance.to_bits(), fresh.distance.to_bits());
        }
        assert!(!has_cache(&c.clone()));
        let mut edited = c.clone_exact_shared();
        assert!(!has_cache(&edited));
        edited.set_uv_curve(c.uv_curve().clone()).unwrap();
        c.set_uv_curve(c.uv_curve().clone()).unwrap();
        assert!(!has_cache(&c));
    }

    #[test]
    fn a_kept_curve_cache_drops_as_a_fresh_one() {
        // The curve cache built by the first global solve, kept on the curve for a
        // caller without one and in the caller's slot for a caller with one, gives the
        // drops of a cache built for each one.
        let k = Kernel::default();
        let mut c = CrvOnSurf::new(&k, uv(), patch().into(), None, 0).unwrap();
        let ivl = c.natural_interval();
        let mut held = None;
        for t in [0.25, 0.6, 0.9] {
            let point = c.evaluate_point(&k, t).unwrap();
            let drop = |c: &mut CrvOnSurf, cache: &mut Option<CurveCache<CurveHandle>>| {
                c.drop_point_base_preserving_breaks(
                    &k,
                    &ivl,
                    point,
                    None,
                    1e-6,
                    None,
                    SolverOperation::Normalize,
                    None,
                    cache,
                )
                .unwrap()
            };
            let fresh = drop(&mut c.clone(), &mut None);
            // the curve's own cache (built by the first drop, then reused)
            let kept = drop(&mut c, &mut None);
            assert!(c.curve_cache.lock().unwrap().is_some());
            // a caller's slot takes precedence and stays the caller's
            if held.is_none() {
                held = c.curve_cache.lock().unwrap().take().map(|(_, cache)| cache);
            }
            let reused = drop(&mut c.clone(), &mut held);
            assert!(held.is_some());
            for d in [kept, reused] {
                assert_eq!(d.success, fresh.success);
                assert_eq!(d.parameter.to_bits(), fresh.parameter.to_bits());
                assert_eq!(d.distance.to_bits(), fresh.distance.to_bits());
            }
        }
    }

    #[test]
    fn evaluate_request_bound_preserves_lifted_derivatives() {
        use crate::surface::offset_surface::OffsetSurface;

        let k = Kernel::default();
        let surface = OffsetSurface::new(&k, 0.15, patch().into(), true, 0).unwrap();
        let curve = CrvOnSurf::new(&k, uv(), surface.into(), None, 0).unwrap();
        let expected = curve.evaluate(&k, 0.3, 3, true, false).unwrap();
        for n in [0, 1, 2, 3, 4, 6, MAX_REQUESTED_DERIVS] {
            let values = curve.evaluate(&k, 0.3, n, true, false).unwrap();
            assert_eq!(values.len(), n + 1);
            let computed = n.min(3) + 1;
            assert_eq!(&values[..computed], &expected[..computed]);
            assert!(values.iter().skip(4).all(|v| *v == Vec3::ZERO));
        }
        // Include every fuzzed giant order and the architecture's own maximum.
        let excessive = [
            (MAX_REQUESTED_DERIVS + 1) as u64,
            2_147_483_648,
            4_294_967_296,
            9_223_372_036_854_775_807,
        ];
        for n in excessive
            .into_iter()
            .filter_map(|n| usize::try_from(n).ok())
            .chain(std::iter::once(usize::MAX))
        {
            assert!(matches!(
                curve.evaluate(&k, 0.3, n, true, false),
                Err(SolidError::InvalidInput {
                    operation: OP_EVAL,
                    ..
                })
            ));
        }
    }

    #[test]
    fn evaluate_excessive_request_preserves_uv_error_precedence() {
        let k = Kernel::default();
        let curve = CrvOnSurf::empty(BSplineCurve::new(2).into(), patch().into()).unwrap();
        let expected = curve.evaluate(&k, 0.3, 3, true, false).unwrap_err();
        assert_eq!(
            curve
                .evaluate(&k, 0.3, usize::MAX, true, false)
                .unwrap_err(),
            expected
        );
    }

    #[test]
    fn shared_surface_copies_preserve_the_face_owner_chain() {
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        use crate::surface::offset_surface::OffsetSurface;

        let k = Kernel::default();
        let face = ObjectRef {
            type_code: crate::geom::assert_array::labels::FACE_TYPE,
            key: ObjectKey(19),
        };
        let offset = OffsetSurface::new(&k, 0.15, patch().into(), true, 0).unwrap();
        let mut surface = Surface::new(crate::surface::surface::SurfaceKind::OffsetSurface(offset));
        surface.set_surface_owner(face, None);
        let curve = CrvOnSurf::new(&k, uv(), surface, None, 0).unwrap();

        for copy in [curve.copy(&k).unwrap(), curve.clone()] {
            assert_eq!(copy.surface().reached_face(), Some(face));
            let crate::surface::surface::SurfaceKind::OffsetSurface(offset) = copy.surface().kind()
            else {
                panic!("copy lost the concrete offset surface");
            };
            assert_eq!(offset.base_surface().reached_face(), Some(face));
        }
    }

    #[test]
    fn copy_of_owning_curve_detaches_the_plane_nurb_cell() {
        use crate::surface::plane::Plane;
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let on = |c: &Curve| match c.kind() {
            CurveKind::CrvOnSurf(c) => c.surface().clone_exact_bounded(),
            _ => panic!("not a curve on a surface"),
        };
        let has_nurb = |c: &Curve| match on(c).kind() {
            SurfaceKind::Plane(p) => p.base().gw_nurb().is_some(),
            _ => panic!("not a curve on a plane"),
        };
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // flag 0 names the same surface upstream (shared cell); flag 1 deep-copies it
        for (flag, shared) in [(0, true), (1, false)] {
            let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
            let curve = Curve::from(CrvOnSurf::new(&k, uv(), plane, Some(domain), flag).unwrap());
            assert!(!has_nurb(&curve));
            let evaluation = curve.clone_exact_bounded();
            let copy = curve.clone();
            on(&curve).natural_uv_domain_with_nurb(&k).unwrap();
            assert!(has_nurb(&curve));
            assert!(has_nurb(&evaluation));
            assert_eq!(has_nurb(&copy), shared);
        }
    }

    #[test]
    fn direct_curve_depth_boundary_rejects_construction_and_replacement() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let plane = || Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let mut nested = uv();
        for _ in 0..MAX_GEOMETRY_NESTING {
            nested = Curve::from(CrvOnSurf::new(&k, nested, plane(), None, 0).unwrap());
        }
        let expected = nested.evaluate_point(&k, 0.25).unwrap();
        assert_eq!(nested.clone().evaluate_point(&k, 0.25).unwrap(), expected);
        assert_eq!(
            nested.copy(&k).unwrap().evaluate_point(&k, 0.25).unwrap(),
            expected
        );
        assert!(matches!(
            CrvOnSurf::new(&k, nested.clone(), plane(), None, 0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            CrvOnSurf::empty(nested.clone(), plane()),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut target = CrvOnSurf::new(&k, uv(), plane(), None, 0).unwrap();
        target.set_breaks_cache(false, vec![0.0, 1.0]);
        let before = target.evaluate_point(&k, 0.25).unwrap();
        assert!(matches!(
            target.set_uv_curve(nested),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(target.evaluate_point(&k, 0.25).unwrap(), before);
        assert_eq!(target.breaks(), &[0.0, 1.0]);
    }

    /// Shared next maps retain the complete chain across native virtual copies.
    fn volume_mapped_curve(
        k: &Kernel,
        tail: crate::surface::volume::Volume,
        prefix_maps: usize,
        offset: bool,
    ) -> CrvOnSurf {
        use crate::geom::transform::Transform;
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::plane::Plane;
        use crate::surface::srf_in_volume::SrfInVolume;
        use crate::surface::volume::{Volume, VolumeKind};

        let mut volume = tail;
        for _ in 0..prefix_maps {
            let mut prefix = Volume::new(VolumeKind::Transform(Transform::IDENTITY));
            prefix.add_next_map(volume, 0).unwrap();
            volume = prefix;
        }
        let mut surface: Surface = SrfInVolume::new(
            k,
            Plane::from_normal(Vec3::ZERO, Vec3::Z).into(),
            true,
            volume,
            0,
            3,
        )
        .unwrap()
        .into();
        if offset {
            surface = OffsetSurface::new(k, 0.125, surface, true, 0)
                .unwrap()
                .into();
        }
        CrvOnSurf::new(k, uv(), surface, None, 3).unwrap()
    }

    #[test]
    fn transform_rejects_volume_growth_without_undoing_the_earlier_cache_edit() {
        use crate::surface::twist_volume::TwistVolume;

        let k = Kernel::default();
        let translation = Vec3::new(2.0, -3.0, 4.0);
        let motion = Axis2Placement::new(translation, Vec3::X, Vec3::Y);
        // Exercise both direct SrfInVolume and the owned OffsetSurface path.
        for offset in [false, true] {
            let twist = TwistVolume::create(Vec3::ZERO, Vec3::Z, Vec3::X, 10.0, 1e-6);
            // Crv depth 0, surface depth 1 (+1 for an offset), volume tail at
            // MAX_GEOMETRY_NESTING.
            let prefix_maps = MAX_GEOMETRY_NESTING - 2 - usize::from(offset);
            let mut curve = volume_mapped_curve(&k, twist, prefix_maps, offset);
            let sample = 0.25;
            let before = curve.evaluate(&k, sample, 1, true, false).unwrap();
            curve
                .transform(&k, &Axis2Placement::IDENTITY, None)
                .unwrap();
            assert_eq!(curve.evaluate(&k, sample, 1, true, false).unwrap(), before);
            let approx = curve
                .get_or_create_bs_approx(&k, 1e-5, Some(&[0.0, 1.0]), Some(true))
                .unwrap();
            let cached_before = approx.evaluate_point(sample).unwrap();
            let gap = curve.bs_approx_max_gap_3d();
            let breaks = curve.breaks();

            assert!(matches!(
                curve.transform(&k, &motion, None),
                Err(SolidError::InvalidInput { .. })
            ));
            // The native cache edit precedes the failed surface transform.
            let cached_after = curve.bs_approx().unwrap().evaluate_point(sample).unwrap();
            assert!((cached_after - cached_before - translation).length() < 1e-12);
            assert_eq!(curve.bs_approx_max_gap_3d(), gap);
            assert_eq!(curve.breaks(), breaks);
            assert_eq!(curve.evaluate(&k, sample, 1, true, false).unwrap(), before);
            for copy in [curve.copy(&k).unwrap(), curve.clone()] {
                assert_eq!(copy.evaluate(&k, sample, 1, true, false).unwrap(), before);
                assert_eq!(
                    copy.bs_approx().unwrap().evaluate_point(sample).unwrap(),
                    cached_after
                );
            }
            if offset {
                // Offset's native nonuniform-scale refusal precedes reaching the
                // full volume chain and must not become a depth refusal.
                assert!(matches!(
                    curve.transform(&k, &motion, Some(Vec3::new(2.0, 3.0, 4.0))),
                    Err(e) if crate::error::upstream_status(&e) == Some(1001)
                ));
                assert_eq!(curve.evaluate(&k, sample, 1, true, false).unwrap(), before);
            }
        }
    }

    #[test]
    fn boundary_transform_allows_absorption_and_an_append_with_one_level_left() {
        use crate::geom::transform::Transform;
        use crate::surface::twist_volume::TwistVolume;
        use crate::surface::volume::{Volume, VolumeKind};

        let k = Kernel::default();
        let translation = Vec3::new(2.0, -3.0, 4.0);
        let motion = Axis2Placement::new(translation, Vec3::X, Vec3::Y);
        for offset in [false, true] {
            let depth_adjustment = usize::from(offset);
            let absorb = volume_mapped_curve(
                &k,
                Volume::new(VolumeKind::Transform(Transform::IDENTITY)),
                MAX_GEOMETRY_NESTING - 2 - depth_adjustment,
                offset,
            );
            let append = volume_mapped_curve(
                &k,
                TwistVolume::create(Vec3::ZERO, Vec3::Z, Vec3::X, 10.0, 1e-6),
                MAX_GEOMETRY_NESTING - 3 - depth_adjustment,
                offset,
            );
            for mut curve in [absorb, append] {
                let sample = 0.25;
                let before = curve.evaluate(&k, sample, 1, true, false).unwrap();
                curve.transform(&k, &motion, None).unwrap();
                let after = curve.evaluate(&k, sample, 1, true, false).unwrap();
                assert!((after[0] - before[0] - translation).length() < 1e-12);
                assert_eq!(after[1], before[1]);
                for copy in [curve.copy(&k).unwrap(), curve.clone()] {
                    assert_eq!(copy.evaluate(&k, sample, 1, true, false).unwrap(), after);
                }
            }
        }
    }

    #[test]
    fn shared_close_knots_remain_exact_through_evaluation_and_approximation() {
        use crate::nurbs::nurbs_srf::allocate_nurb_surface;
        let k = Kernel::default();
        let delta = 1.0e-9;
        let sample = 0.75;
        let mut raw = allocate_nurb_surface(2, 1, 1, 1, 4, 3).unwrap();
        raw.u_knots_mut()
            .copy_from_slice(&[0.0, 0.0, delta, 1.0, 1.0]);
        raw.v_knots_mut().copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        for i in 0..3 {
            for j in 0..2 {
                let p = raw.cpt_mut(i, j).unwrap();
                p.x = i as f64;
                p.y = j as f64;
                p.z = 0.0;
                p.w = 1.0;
            }
        }
        let surface = BSplineSurface::from_nurb(raw, true);
        let direct = surface
            .evaluate_point(Point2::new(delta * sample, 0.25))
            .unwrap();
        let normalized = surface
            .copy()
            .evaluate_point(Point2::new(delta * sample, 0.25))
            .unwrap();
        assert!((normalized - direct).length() > 0.5);
        let mut raw_uv = allocate_nurb_curve(1, 1, 3).unwrap();
        raw_uv.knots_mut().copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        for (p, u) in raw_uv.cpts_mut().iter_mut().zip([0.0, delta]) {
            p.x = u;
            p.y = 0.25;
            p.z = f64::MAX;
            p.w = -f64::MAX;
        }
        let mut curve = CrvOnSurf::new(
            &k,
            Curve::from(BSplineCurve::from_nurb(raw_uv, 2, false)),
            surface.into(),
            None,
            0,
        )
        .unwrap();
        for copy in [curve.copy(&k).unwrap(), curve.clone()] {
            assert_eq!(copy.evaluate_point(&k, sample).unwrap(), direct);
            assert_eq!(
                copy.evaluate(&k, sample, 1, true, false).unwrap(),
                curve.evaluate(&k, sample, 1, true, false).unwrap()
            );
        }
        // Native owned Crv copies still call virtual Surface::copy; an offset
        // with an unowned base must keep that base's original raw geometry.
        for owner_flag in 1..=3 {
            let offset = crate::surface::offset_surface::OffsetSurface::new(
                &k,
                0.15,
                curve.surface().clone_for_evaluation().unwrap(),
                false,
                0,
            )
            .unwrap();
            let owned = CrvOnSurf::new(
                &k,
                curve.uv_curve().clone_exact_bounded(),
                offset.into(),
                None,
                owner_flag,
            )
            .unwrap();
            let expected = direct + Vec3::Z * 0.15;
            for copy in [owned.clone(), owned.copy(&k).unwrap()] {
                assert!((copy.evaluate_point(&k, sample).unwrap() - expected).length() < 1e-12);
            }
        }
        let (approximation, gap) = curve
            .approximate_curve(&k, &[0.0, 1.0], 1e-6, true)
            .unwrap();
        assert!(gap <= 1e-6);
        assert!((approximation.evaluate_point(sample).unwrap() - direct).length() <= 1e-6);
    }

    #[test]
    fn construct_and_query() {
        let k = &Kernel::default();
        let c = CrvOnSurf::new(k, uv(), patch().into(), None, 1).unwrap();
        assert_eq!(c.owner_flag(), 1);
        assert!(c.need_breaks());
        assert!(c.is_kind_of(CrvOnSurf::TYPE) && c.is_kind_of(crate::curve::curve::p2::TYPE));
        assert_eq!(c.type_string(), "SmCrvOnSurf_TYPE");
        assert_eq!(c.natural_interval().max(), 1.0);
        assert!(c
            .approx_eq(k, &c.copy(&Kernel::default()).unwrap())
            .unwrap());
        let l = CrvOnSurf::from_uv_line(
            &Kernel::default(),
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 1.0),
            patch().into(),
            None,
            7,
        )
        .unwrap();
        assert_eq!(l.owner_flag(), 1);
        let p = l.evaluate_point(k, 0.5).unwrap();
        assert!((p.z - 0.25).abs() < 1e-12);
    }

    #[test]
    fn huge_derivative_orders_are_rejected() {
        // fuzz: `n = 2^31` sized the output allocation (abort)
        let c = CrvOnSurf::new(&Kernel::default(), uv(), patch().into(), None, 0).unwrap();
        for n in [crate::curve::MAX_EVAL_DERIVS + 1, 1 << 31, usize::MAX] {
            assert!(matches!(
                c.evaluate(&Kernel::default(), 0.3, n, true, false),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn evaluate_lifts_derivatives() {
        let k = &Kernel::default();
        let c = CrvOnSurf::new(k, uv(), patch().into(), None, 0).unwrap();
        let d = c.evaluate(k, 0.3, 5, true, false).unwrap();
        assert_eq!(d.len(), 6);
        let p = c.evaluate_point(k, 0.3).unwrap();
        assert!((d[0] - p).length() < 1e-12);
        // finite difference of the tangent
        let h = 1e-6;
        let a = c.evaluate_point(k, 0.3 - h).unwrap();
        let b = c.evaluate_point(k, 0.3 + h).unwrap();
        let fd = (b - a) / (2.0 * h);
        assert!((fd - d[1]).length() < 1e-6);
        assert_eq!(d[4], Vec3::new(0.0, 0.0, 0.0));
    }

    #[test]
    fn cached_knots_and_edits() {
        let k = Kernel::default();
        let mut c = CrvOnSurf::new(&Kernel::default(), uv(), patch().into(), None, 0).unwrap();
        assert_eq!(c.knots(&k, None).unwrap(), (vec![0.0, 1.0], vec![4, 4]));
        assert!(!c.need_breaks());
        c.set_breaks_cache(false, vec![0.0, 0.25, 1.0]);
        let (kn, m) = c.knots(&k, None).unwrap();
        assert_eq!(kn, vec![0.0, 0.25, 1.0]);
        assert_eq!(m, vec![4, 2, 4]);
        assert_eq!(c.number_natural_knots(&k).unwrap(), 10);
        let (min, conts) = c.calculate_continuities(&k, CONTINUITY_ANGLE).unwrap();
        assert_eq!(conts.len(), 3);
        assert_ne!(min, ContinuityType::Undefined);
        c.edit_parameterization(&Kernel::default(), &Extent1d::from_min_max(0.0, 2.0))
            .unwrap();
        assert_eq!(c.breaks(), &[0.0, 0.5, 2.0]);
        let mut ivl = Extent1d::from_min_max(0.5, 1.5);
        let err = c.trim(&k, &mut ivl, TrimMode::Notify).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Trim
            })
        );
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
        assert_eq!(
            c.reverse_parameterization(&Kernel::default(), &ivl)
                .unwrap_err()
                .curve_failure(),
            Some(&CurveFailure::BaseCurveNotOwned {
                edit: CurveEdit::Reparametrise
            })
        );
    }

    #[test]
    fn approximation_cache() {
        let mut c = CrvOnSurf::new(&Kernel::default(), uv(), patch().into(), None, 1).unwrap();
        let (bs, gap) = c
            .approximate_curve(&Kernel::default(), &[0.0, 1.0], 1e-6, false)
            .unwrap();
        assert!(gap <= 1e-6);
        assert!(bs.number_control_points().unwrap() >= 4);
        assert!(c.bs_approx().is_some());
        assert!(!c.parametrization_matches());
        let ivl = c.natural_interval();
        let req = BoundingBoxRequest {
            normal: true,
            pseudo: false,
            polar: false,
        };
        // the default approximation matches the parameterisation: rebuilt
        let b = c
            .calculate_bounding_box(&Kernel::default(), &ivl, req, true)
            .unwrap();
        assert!(b.normal.is_some());
        assert!(c.parametrization_matches());
    }

    #[test]
    fn lifts_match_the_formulas() {
        let cs = Vec3::new(1.0, 2.0, 0.0);
        let css = Vec3::new(3.0, 4.0, 0.0);
        let e = Vec3::new(1.0, 0.0, 0.0);
        let v = lift_second_derivative(cs, css, e, e, [e, e, e]);
        assert_eq!(v.x, 3.0 + 4.0 + 1.0 + 4.0 + 4.0);
        let w = lift_third_derivative([cs, css, css], [e, e], [e, e, e], [e, e, e, e]);
        assert_eq!(
            w.x,
            3.0 + 4.0 + 9.0 + 3.0 * 10.0 + 24.0 + 1.0 + 6.0 + 12.0 + 8.0
        );
    }

    #[test]
    fn read_stops_at_the_surface() {
        use crate::topology::database_io::InputStream;
        let text = "0 0 1 1 SmCrvOnSurf Domain of interest \n1 SmCrvOnSurf Has breaks flag \n";
        let mut db = DatabaseReader::with_stream(FileType::Ascii, InputStream::new(text.into()));
        assert!(CrvOnSurf::read_from_db(&Kernel::default(), &mut db, 0).is_err());
    }

    #[test]
    fn offset_approximation_keeps_duplicate_supplied_breaks_and_reuses_the_cache() {
        use crate::surface::offset_surface::OffsetSurface;

        let k = Kernel::default();
        let surface = OffsetSurface::new(&k, -0.1, patch().into(), true, 0).unwrap();
        let mut curve = CrvOnSurf::new(&k, uv(), surface.into(), None, 0).unwrap();
        let breaks = [0.0, 0.5, 0.5, 1.0];
        let (approximation, gap) = curve.approximate_curve(&k, &breaks, 1e-4, true).unwrap();
        assert_eq!(curve.breaks(), &breaks);
        let point = approximation.evaluate_point(0.4).unwrap();
        assert!(point.distance(curve.evaluate_point(&k, 0.4).unwrap()) <= 1e-4);
        let reused = curve
            .get_or_create_bs_approx(&k, gap, Some(&breaks), Some(true))
            .unwrap();
        assert_eq!(reused.evaluate_point(0.4).unwrap(), point);
        assert_eq!(curve.bs_approx_max_gap_3d(), gap);
        assert_eq!(curve.breaks(), &breaks);
    }

    #[test]
    fn wr36_surface_curve_max_distance_single_sample_midpoint() {
        use crate::curve::hermite_curve::HermiteCurve;
        use crate::geom::vector2d::Vec2;
        use crate::surface::plane::Plane;

        let off = Kernel::default();
        let on = Kernel::default();

        let domain = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let plane = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &domain,
        ));
        // `C(t) = (t, 0, 0)` on `z = 0` plane (`normal = +Z`) over `[0, 1]`.
        let cos = CrvOnSurf::from_uv_line(
            &off,
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            plane,
            Some(domain),
            0,
        )
        .unwrap();
        let ivl = Extent1d::from_min_max(0.0, 1.0);

        // `other(t) = (t, t(1 - t), 2t(1 - t))`: at `t = 0.5`, `other(0.5) = (0.5, 0.25, 0.5)`
        // and `other'(0.5) = (1, 0, 0)`, so `(0.5, 0, 0)` drops orthogonally to `t = 0.5`
        // with normal distance `0.5` and lateral deviation `0.25`.
        let other = Curve::from(HermiteCurve::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 2.0),
            Point3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, -1.0, -2.0),
            3,
        ));

        // `per = 0.5` samples the midpoint for both orientations.
        for (start, end) in [(0.0, 1.0), (1.0, 0.0)] {
            let g_on = cos
                .surface_curve_max_distance_between(&on, &ivl, &other, start, end, 1, 1.0e-5, None)
                .unwrap();
            assert!((g_on.max_dist - 0.5).abs() < 1.0e-12, "{g_on:?}");
            assert!((g_on.max_dev - 0.25).abs() < 1.0e-12, "{g_on:?}");
            assert!((g_on.curve_t_dist - 0.5).abs() < 1.0e-12, "{g_on:?}");
            assert!((g_on.other_t_dist - 0.5).abs() < 1.0e-12, "{g_on:?}");
            assert!((g_on.curve_t_dev - 0.5).abs() < 1.0e-12, "{g_on:?}");
            assert!((g_on.other_t_dev - 0.5).abs() < 1.0e-12, "{g_on:?}");
        }

        // Sub-interval `[0.0, 0.5]` against a constant-offset curve `(t, 0.75, 2.0)`:
        // midpoint is `0.25`, with normal distance `2.0` and lateral deviation `0.75`.
        let shifted = Curve::from(HermiteCurve::new(
            Point3::new(0.0, 0.75, 2.0),
            Vec3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 0.75, 2.0),
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let sub = Extent1d::from_min_max(0.0, 0.5);
        let sub_on = cos
            .surface_curve_max_distance_between(&on, &sub, &shifted, 0.0, 0.5, 1, 1.0e-5, None)
            .unwrap();
        assert!((sub_on.max_dist - 2.0).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.max_dev - 0.75).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.curve_t_dist - 0.25).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.other_t_dist - 0.25).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.curve_t_dev - 0.25).abs() < 1.0e-12, "{sub_on:?}");
        assert!((sub_on.other_t_dev - 0.25).abs() < 1.0e-12, "{sub_on:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
