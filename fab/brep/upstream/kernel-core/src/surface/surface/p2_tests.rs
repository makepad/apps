
    use super::*;

    /// A procedural blend (a round rolled between two faces) has a content digest: the same for
    /// its copy, another for a blend of another size or between other faces, and none when a
    /// support is itself a blend. So the incremental check and the tolerance update after a
    /// boolean meet a fillet a later operation left as it was as clean, instead of measuring its
    /// edges' gaps on the exact blend again at every step after it.
    #[test]
    fn a_procedural_blend_has_a_digest_of_what_it_evaluates() {
        use crate::geom::content::{Content, Digest};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::surface::procedural_blend::{BlendDefinitionInput, ProceduralBlend};

        let k = Kernel::default();
        let square = |z: f64| {
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, z),
                Point3::new(10.0, 0.0, z),
                Point3::new(0.0, 10.0, z),
                Point3::new(10.0, 10.0, z),
            )
            .unwrap()
        };
        let line = || {
            BSplineCurve::create_line_segment(
                3,
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
            )
            .unwrap()
        };
        let (leader, seed0, seed1) = (line(), line(), line());
        let blend = |s0: &Surface, s1: &Surface, offset: f64| {
            let input = BlendDefinitionInput {
                supports: [s0, s1],
                sides: [1.0, -1.0],
                offsets: [offset, offset],
                law: None,
                order: 1,
                thumbweight: 0.0,
                leader: &leader,
                seeds: [&seed0, &seed1],
                bound: 1e-6,
                chamfer: None,
            };
            Surface::from(
                ProceduralBlend::create(&k, &square(0.0), &input, |_, w| w < 1.0).unwrap(),
            )
        };
        let digest = |s: &Surface| {
            let mut d = Digest::new();
            s.content(&mut d).map(|()| d.finish())
        };
        let (s0, s1) = (Surface::from(square(0.0)), Surface::from(square(1.0)));
        let round = blend(&s0, &s1, 2.0);
        let id = digest(&round).expect("a blend between plain faces has a digest");
        assert_eq!(digest(&round.clone()), Some(id), "its copy evaluates alike");
        assert_ne!(digest(&blend(&s0, &s1, 3.0)), Some(id), "another size");
        assert_ne!(
            digest(&blend(&s0, &Surface::from(square(2.0)), 2.0)),
            Some(id),
            "other faces"
        );
        assert_eq!(
            digest(&blend(&round, &s1, 2.0)),
            None,
            "a blend on a blend has none, as before"
        );
    }
    use crate::geom::extent3d::Extent3d;
    use crate::geom::tree::NodeId;
    use crate::geom::vector2d::Vec2;

    /// A nonplanar cubic generator is accepted by the revolution constructor and its
    /// exact NURB construction. Reversing its NURB must not silently leave the old
    /// analytic definition behind when the planar-generator recognizer refuses it.
    #[test]
    fn reversing_a_nonplanar_revolution_is_consistent_or_fails_unchanged() {
        use crate::curve::curve::CurveKind;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;

        fn assert_aligned(k: &Kernel, r: &SurfOfRevolution) {
            // Quarter turns are exact segment boundaries of the rational circle,
            // so these fractions agree in the angular and NURB parameterizations.
            for u in [0.25, 0.5, 0.75] {
                for v in [0.25, 0.5, 0.75] {
                    let point = r
                        .base()
                        .evaluate_point(r.base().natural_uv_domain().evaluate(u, v))
                        .unwrap();
                    let analytic = r
                        .evaluate_step_point(k, r.step_uv_domain().evaluate(u, v))
                        .unwrap();
                    let gap = (point - analytic).length();
                    assert!(gap <= 1e-9, "{u} {v}: analytic/NURB gap {gap}");
                }
            }
        }

        let k = Kernel::default();
        // The existing r3b_rev_bez3d_0_False_0 golden's noncoplanar Bezier polygon.
        let profile = NurbCurve::new(
            vec![
                CPoint::new(2.0, 0.0, 0.0, 1.0),
                CPoint::new(2.5, 0.4, 0.5, 1.0),
                CPoint::new(3.2, -0.2, 1.7, 1.0),
                CPoint::new(2.7, 0.3, 3.0, 1.0),
            ],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let mut original = SurfOfRevolution::new(
            &k,
            Curve::from(BSplineCurve::from_nurb(profile, 3, false)),
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0),
            false,
        )
        .unwrap();
        assert!(!original.planar_generator());
        original.make_nurb(&k).unwrap();
        assert!(original.base().gw_nurb().is_some());
        assert_aligned(&k, &original);

        for param in [SurfParamType::U, SurfParamType::V] {
            let mut surface = Surface::from(original.clone_exact());
            let domain = original.base().natural_uv_domain();
            // Exercise the public wrapper before taking its exact concrete snapshot.
            // clone_exact preserves the stored knot vectors for the refusal comparison.
            let points: Vec<_> = [0.25, 0.5, 0.75]
                .into_iter()
                .flat_map(|u| {
                    [0.25, 0.5, 0.75]
                        .into_iter()
                        .map(move |v| domain.evaluate(u, v))
                })
                .map(|uv| (uv, surface.evaluate_point(&k, uv).unwrap()))
                .collect();
            let SurfaceKind::SurfOfRevolution(actual) = surface.kind() else {
                panic!("the constructed surface is a revolution");
            };
            let before = actual.clone_exact();
            let owner = (
                surface.owner,
                surface.owner_chain_face,
                surface.owner_zone_tol_3d,
            );
            let definition_kept = surface.definition.is_some();
            let has_trim_cache = surface.has_trim_cache();
            let result = surface.reverse(&k, param);
            let SurfaceKind::SurfOfRevolution(after) = surface.kind() else {
                panic!("reversal changed the surface kind");
            };
            if result.is_err() {
                assert_eq!(
                    (
                        surface.owner,
                        surface.owner_chain_face,
                        surface.owner_zone_tol_3d
                    ),
                    owner
                );
                assert_eq!(surface.definition.is_some(), definition_kept);
                assert_eq!(surface.has_trim_cache(), has_trim_cache);
                for (uv, point) in &points {
                    assert_eq!(
                        surface.evaluate_point(&k, *uv).unwrap(),
                        *point,
                        "refusal changed the public surface at {uv:?}"
                    );
                }
                assert_eq!(after.base().gw_nurb(), before.base().gw_nurb());
                assert_eq!(after.position(), before.position());
                assert_eq!(after.step_uv_domain(), before.step_uv_domain());
                assert_eq!(after.swap_uv(), before.swap_uv());
                assert_eq!(after.planar_generator(), before.planar_generator());
                assert_eq!(after.make_nurb_gen_curve(), before.make_nurb_gen_curve());
                assert_eq!(after.polar_converter(), before.polar_converter());
                match (after.polar_curve(), before.polar_curve()) {
                    (Some(a), Some(b)) => {
                        assert_eq!(a.base().gw_nurb(), b.base().gw_nurb());
                        assert_eq!(a.canonical(), b.canonical());
                        assert_eq!(a.polar_converter(), b.polar_converter());
                    }
                    (None, None) => {}
                    _ => panic!("refusal changed the stored sweep circle"),
                }
                let CurveKind::BSpline(a) = after.gen_curve().unwrap().kind() else {
                    panic!("reversal changed the generator kind");
                };
                let CurveKind::BSpline(b) = before.gen_curve().unwrap().kind() else {
                    panic!("the original generator is a B-spline");
                };
                assert_eq!(a.gw_nurb(), b.gw_nurb());
            } else {
                // A future exact reversal is allowed: it must reflect the old net
                // and keep the analytic definition aligned with that reflected net.
                for u in [0.25, 0.5, 0.75] {
                    for v in [0.25, 0.5, 0.75] {
                        let (old_u, old_v) = if param == SurfParamType::U {
                            (1.0 - u, v)
                        } else {
                            (u, 1.0 - v)
                        };
                        let old = before
                            .base()
                            .evaluate_point(
                                before.base().natural_uv_domain().evaluate(old_u, old_v),
                            )
                            .unwrap();
                        let new = after
                            .base()
                            .evaluate_point(after.base().natural_uv_domain().evaluate(u, v))
                            .unwrap();
                        assert!((new - old).length() <= 1e-9);
                    }
                }
            }
            assert_aligned(&k, after);
        }
    }

    #[test]
    fn canonical_spheres_and_tori_reverse_their_public_parameterization() {
        use crate::surface::sphere::SphereOptions;
        use crate::surface::torus::TorusOptions;

        fn make(k: &Kernel, torus: bool, lazy: bool, inside: bool) -> Surface {
            let frame = Axis2Placement::default();
            if torus {
                let options = TorusOptions {
                    inside_out: inside,
                    ..TorusOptions::default()
                };
                Surface::from(
                    if lazy {
                        Torus::new(
                            k,
                            Point3::ZERO,
                            Vec3::X,
                            Vec3::Y,
                            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
                            4.0,
                            1.5,
                            options,
                        )
                    } else {
                        Torus::create_canonical(k, &frame, 4.0, 1.5, options, None)
                    }
                    .unwrap(),
                )
            } else {
                Surface::from(
                    if lazy {
                        Sphere::new(
                            k,
                            Point3::ZERO,
                            Vec3::X,
                            Vec3::Y,
                            Extent2d::from_bounds(0.0, -90.0, 360.0, 90.0),
                            2.0,
                            SphereOptions {
                                inside_out: inside,
                                ..SphereOptions::default()
                            },
                        )
                    } else {
                        Sphere::create_canonical(k, &frame, if inside { -2.0 } else { 2.0 })
                    }
                    .unwrap(),
                )
            }
        }

        let k = Kernel::default();
        for torus in [false, true] {
            for inside in [false, true] {
                let original = make(&k, torus, false, inside);
                let old_domain = original.natural_uv_domain_with_nurb(&k).unwrap();
                for lazy in [false, true] {
                    for param in [SurfParamType::U, SurfParamType::V] {
                        let mut surface = make(&k, torus, lazy, inside);
                        let built = match surface.kind() {
                            SurfaceKind::Sphere(s) => s.base().base().gw_nurb().is_some(),
                            SurfaceKind::Torus(t) => t.base().base().gw_nurb().is_some(),
                            _ => panic!("the constructed canonical kind"),
                        };
                        assert_eq!(built, !lazy);
                        // The lazy candidate reaches Reverse before evaluation, so the
                        // public edit constructs its own net.
                        surface.reverse(&k, param).unwrap();
                        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
                        for u in [0.25, 0.5, 0.75] {
                            for v in [0.25, 0.5, 0.75] {
                                let old_uv = if param == SurfParamType::U {
                                    old_domain.evaluate(1.0 - u, v)
                                } else {
                                    old_domain.evaluate(u, 1.0 - v)
                                };
                                let uv = domain.evaluate(u, v);
                                let old = original.evaluate_point(&k, old_uv).unwrap();
                                let point = surface.evaluate_point(&k, uv).unwrap();
                                let case = format!("torus={torus}, inside={inside}, lazy={lazy}, {param:?}, {u}, {v}");
                                assert!((point - old).length() <= 1e-9, "reflected point: {case}");
                                let old_normal = original
                                    .evaluate_normal(&k, old_uv, Side::Left, Side::Left)
                                    .unwrap();
                                let normal = surface
                                    .evaluate_normal(&k, uv, Side::Left, Side::Left)
                                    .unwrap();
                                assert!(
                                    (normal + old_normal).length() <= 1e-9,
                                    "reversed normal: {case}"
                                );
                                let base = match surface.kind() {
                                    SurfaceKind::Sphere(s) => s.base().base(),
                                    SurfaceKind::Torus(t) => t.base().base(),
                                    _ => panic!("reversal changed the canonical kind"),
                                };
                                let nurb = base.evaluate_point(uv).unwrap();
                                let step = surface.convert_uv_from_nurbs_to_step(&k, uv).unwrap();
                                let analytic = surface.evaluate_step_point(&k, step).unwrap();
                                assert!(
                                    (point - nurb).length() <= 1e-9,
                                    "public/NURB point: {case}"
                                );
                                assert!(
                                    (nurb - analytic).length() <= 1e-9,
                                    "analytic/NURB quarter grid: {case}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn circular_boundaries_keep_their_exact_common_plane() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        for radii in [vec![10.0], vec![10.0, 8.0]] {
            let curves: Vec<_> = radii
                .iter()
                .map(|&radius| {
                    Curve::from(
                        Ellipse::new_circle(
                            &k,
                            Vec3::new(0.0, 0.0, 20.0),
                            Vec3::X,
                            Vec3::Y,
                            Extent1d::from_min_max(0.0, 360.0),
                            radius,
                            &EllipseOptions::default(),
                        )
                        .unwrap(),
                    )
                })
                .collect();
            let plane = plane_on_ellipses(&k, &curves).unwrap();
            let SurfaceKind::Plane(p) = plane.kind() else {
                panic!("the boundary defines a plane");
            };
            assert_eq!(p.position().origin().z, 20.0);
            assert_eq!(p.position().x_axis().z, 0.0);
            assert_eq!(p.position().y_axis().z, 0.0);
        }
    }

    #[test]
    fn nearby_ellipse_planes_are_not_one_exact_plane() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let curves: Vec<_> = [20.0, f64::from_bits(20.0_f64.to_bits() + 1)]
            .into_iter()
            .zip([10.0, 8.0])
            .map(|(height, radius)| {
                Curve::from(
                    Ellipse::new_circle(
                        &k,
                        Vec3::new(0.0, 0.0, height),
                        Vec3::X,
                        Vec3::Y,
                        Extent1d::from_min_max(0.0, 360.0),
                        radius,
                        &EllipseOptions::default(),
                    )
                    .unwrap(),
                )
            })
            .collect();
        assert!(plane_on_ellipses(&k, &curves).is_err());
    }

    fn bilinear() -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(2.0, 3.0, 1.0),
            )
            .unwrap(),
        )
    }

    /// `SetCanonical`'s `SM_NO_PRE_EDIT` / `SM_NO_POST_EDIT` of each edited surface, in
    /// upstream's order: the B-spline kinds notify themselves (the stored trimmed
    /// surface cache deleted at `SM_NO_PRE_EDIT`), an offset only its base surface (it
    /// has no extended one here), a surface in a volume itself around its base.
    #[test]
    fn swap_uv_notifying_names_each_edited_surface() {
        use crate::surface::volume::{Volume, VolumeKind};
        use NotifyOperation::{PostEdit, PreEdit};
        let k = Kernel::default();
        let mut ctx = Context::default();
        let mut run = |s: &mut Surface| {
            let mut events = Vec::new();
            s.swap_uv_notifying(&k, &mut |slot, type_code, op| {
                events.push((ctx.geometry_key(slot)?, type_code, op));
                Ok(())
            })
            .map(|()| events)
        };

        for mut s in [
            bilinear(),
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
        ] {
            s.attach_trim_cache(|_| {}).unwrap();
            assert!(s.has_trim_cache());
            let ty = s.type_code();
            let events = run(&mut s).unwrap();
            let key = s.notify_key().unwrap();
            assert_eq!(events, vec![(key, ty, PreEdit), (key, ty, PostEdit)]);
            assert!(!s.has_trim_cache());
            // the plain entry point notifies nobody
            s.swap_uv(&k).unwrap();
        }

        let mut off = Surface::from(OffsetSurface::new(&k, 1.0, bilinear(), true, 0).unwrap());
        let events = run(&mut off).unwrap();
        assert!(off.notify_key().is_none());
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.1 == BSplineSurface::TYPE));
        assert_eq!(events[0].0, events[1].0);
        assert_eq!((events[0].2, events[1].2), (PreEdit, PostEdit));

        // SmSrfInVolume::SwapUV: its own PRE/POST around its base surface's
        let in_volume = |owner_flag| {
            Surface::from(
                SrfInVolume::new(
                    &k,
                    bilinear(),
                    true,
                    Volume::new(VolumeKind::Base),
                    0,
                    owner_flag,
                )
                .unwrap(),
            )
        };
        let mut siv = in_volume(3);
        let ty = siv.type_code();
        let events = run(&mut siv).unwrap();
        let own = siv.notify_key().unwrap();
        let SurfaceKind::SrfInVolume(v) = &siv.kind else {
            panic!("not a surface in a volume");
        };
        let base = v.surface().notify_key().unwrap();
        assert_ne!(own, base);
        let b = BSplineSurface::TYPE;
        assert_eq!(
            events,
            vec![
                (own, ty, PreEdit),
                (base, b, PreEdit),
                (base, b, PostEdit),
                (own, ty, PostEdit)
            ]
        );
        // an unowned surface is refused before any notification
        let mut unowned = in_volume(2);
        assert!(run(&mut unowned).is_err());
        assert!(unowned.notify_key().is_none());
    }

    #[test]
    fn pending_geometry_is_one_lifo_stack_past_its_inline_entries() {
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let mut pending = PendingGeometry::default();
        let mut popped = Vec::new();
        // interleaved pushes and pops across the inline/heap boundary
        for round in 0..3 {
            for depth in 0..(PENDING_INLINE + 5) {
                pending.push((NestedGeometry::Surface(&plane), 100 * round + depth));
            }
            for _ in 0..4 {
                popped.push(pending.pop().map(|(_, d)| d));
            }
        }
        while let Some((_, d)) = pending.pop() {
            popped.push(Some(d));
        }
        let mut model = Vec::new();
        let mut expect = Vec::new();
        for round in 0..3 {
            for depth in 0..(PENDING_INLINE + 5) {
                model.push(100 * round + depth);
            }
            for _ in 0..4 {
                expect.push(model.pop());
            }
        }
        while let Some(d) = model.pop() {
            expect.push(Some(d));
        }
        assert_eq!(popped, expect);
        assert!(pending.pop().is_none());
    }

    #[test]
    fn evaluation_copy_leaf_depth_boundary_matches_general_walk() {
        for surface in [
            bilinear(),
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
        ] {
            for depth in [
                0,
                MAX_GEOMETRY_NESTING,
                MAX_GEOMETRY_NESTING + 1,
                usize::MAX,
            ] {
                let general = check_geometry_nesting(
                    NestedGeometry::Surface(&surface),
                    depth,
                    "surface::surface::p2::clone_for_evaluation",
                );
                let leaf = surface.check_evaluation_copy_depth(depth);
                assert_eq!(format!("{leaf:?}"), format!("{general:?}"));
                assert_eq!(leaf.is_ok(), depth <= MAX_GEOMETRY_NESTING);
            }
        }
    }

    #[test]
    fn retained_end_definition_obeys_geometry_depth_limit() {
        use crate::surface::procedural_blend::corner::{CornerDefinition, EndDefinition};

        for mut root in [
            bilinear(),
            Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z)),
        ] {
            root.definition = Some(Box::new(KeptDefinition::Corner(CornerDefinition::End(
                EndDefinition {
                    support: Box::new(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z))),
                    boundary: Vec::new(),
                },
            ))));
            assert!(root
                .check_evaluation_copy_depth(MAX_GEOMETRY_NESTING - 1)
                .is_ok());
            assert!(matches!(
                root.check_evaluation_copy_depth(MAX_GEOMETRY_NESTING),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn retained_swept_definition_obeys_geometry_depth_limit() {
        use crate::surface::procedural_blend::corner::{CornerDefinition, SweptDefinition};

        let mut root = bilinear();
        root.definition = Some(Box::new(KeptDefinition::Corner(CornerDefinition::Swept(
            SweptDefinition {
                common: Box::new(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z))),
                axis_point: Vec3::ZERO,
                axis: Vec3::Z,
                centres: [Vec3::X, Vec3::Y],
                radius: 1.0,
                tol: 1e-6,
            },
        ))));
        assert!(root
            .check_evaluation_copy_depth(MAX_GEOMETRY_NESTING - 1)
            .is_ok());
        assert!(matches!(
            root.check_evaluation_copy_depth(MAX_GEOMETRY_NESTING),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn evaluation_copy_bounds_compound_surface_nesting() {
        let mut surface = Surface::from(BSplineSurface::new());
        for _ in 0..MAX_GEOMETRY_NESTING {
            surface = Surface::from(StepSurface::new(surface, true).unwrap());
        }
        assert!(surface.clone_for_evaluation().is_ok());
        assert!(matches!(
            StepSurface::new(surface.clone(), true),
            Err(SolidError::InvalidInput { .. })
        ));
        // The general iso constructor checks before clamping through nested bases.
        assert!(crate::curve::iso_curve::IsoCurve::from_surface(
            &Kernel::default(),
            surface,
            SurfParamType::U,
            0.5,
            true,
            true,
        )
        .is_err());
    }

    #[test]
    fn constructors_bound_nested_trim_curves_and_volume_maps() {
        use crate::curve::offset_curve::OffsetCurve;
        use crate::surface::volume::{Volume, VolumeKind};
        let mut curve = Curve::from(BSplineCurve::new(3));
        for _ in 0..MAX_GEOMETRY_NESTING - 1 {
            curve = Curve::from(
                OffsetCurve::new(3, curve, Extent1d::from_raw(0.0, 1.0), Vec3::Z, 1.0, true)
                    .unwrap(),
            );
        }
        let bounded = |curve| {
            CurveBoundedSurface::new(
                Surface::from(BSplineSurface::new()),
                vec![curve],
                vec![],
                true,
            )
        };
        let surface = Surface::from(bounded(curve.clone()).unwrap());
        assert!(surface.clone_for_evaluation().is_ok());
        let curve = Curve::from(
            OffsetCurve::new(3, curve, Extent1d::from_raw(0.0, 1.0), Vec3::Z, 1.0, true).unwrap(),
        );
        assert!(matches!(
            bounded(curve),
            Err(SolidError::InvalidInput { .. })
        ));

        // MAX_GEOMETRY_NESTING maps fit below a wrapper, one more only on its own
        let mut volume = Volume::new(VolumeKind::Base);
        for _ in 0..MAX_GEOMETRY_NESTING - 1 {
            volume = Volume::with_maps(VolumeKind::Base, None, Some(volume)).unwrap();
        }
        let in_volume = |volume| {
            SrfInVolume::new(
                &Kernel::default(),
                Surface::from(BSplineSurface::new()),
                true,
                volume,
                0,
                3,
            )
        };
        let surface = Surface::from(in_volume(volume.clone()).unwrap());
        assert!(surface.clone_for_evaluation().is_ok());
        volume
            .add_next_map(Volume::new(VolumeKind::Base), 2)
            .unwrap();
        assert!(matches!(
            in_volume(volume.clone()),
            Err(SolidError::InvalidInput { .. })
        ));
        // a chain at the limit refuses one more map, leaving it unchanged
        let before = volume.clone();
        assert!(matches!(
            volume.add_next_map(Volume::new(VolumeKind::Base), 2),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(format!("{volume:?}"), format!("{before:?}"));
        assert!(matches!(
            Volume::with_maps(VolumeKind::Base, None, Some(volume)),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn curve_on_surface_rejects_surface_depth_before_domain_and_owned_copy() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        let k = Kernel::default();
        let mut surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        for _ in 0..MAX_GEOMETRY_NESTING {
            surface = Surface::from(StepSurface::new(surface, true).unwrap());
        }
        assert!(surface.clone_for_evaluation().is_ok());
        for owner_flag in 0..=3 {
            assert!(matches!(
                CrvOnSurf::new(
                    &k,
                    Curve::from(BSplineCurve::new(2)),
                    surface.clone_for_evaluation().unwrap(),
                    None,
                    owner_flag,
                ),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert!(matches!(
            CrvOnSurf::from_uv_line(
                &k,
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 1.0),
                surface.clone_for_evaluation().unwrap(),
                None,
                2,
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            CrvOnSurf::empty(Curve::from(BSplineCurve::new(2)), surface),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// An offset chain is walked into its base by the evaluation copy (and bounded).
    #[test]
    fn evaluation_copy_walks_offset_bases() {
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let off = Surface::from(OffsetSurface::new(&k, 1.0, plane, true, 0).unwrap());
        let copy = off.clone_for_evaluation().unwrap();
        let uv = Point2::new(0.25, 0.5);
        assert_eq!(
            copy.evaluate_point(&k, uv).unwrap(),
            off.evaluate_point(&k, uv).unwrap()
        );
        // the deepest chain the constructor allows is copied or refused, never overflows
        let mut deep = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let mut levels = 0;
        while let Ok(o) = OffsetSurface::new(&k, 0.0, deep.clone(), true, 0) {
            deep = Surface::from(o);
            levels += 1;
            assert!(levels <= MAX_GEOMETRY_NESTING);
        }
        assert!(levels >= 10);
        let _ = deep.clone_for_evaluation();
    }

    #[test]
    fn failed_zero_tangent_eval_keeps_the_written_position_and_derivatives() {
        let k = &Kernel::default();
        let surface = Surface::from(
            BSplineSurface::create_bilinear_surface(Vec3::ZERO, Vec3::ZERO, Vec3::Y, Vec3::Y)
                .unwrap(),
        );
        let mut eval = SurfaceEval::new(k, Some(&surface));
        eval.set_uv(Point2::new(0.5, 0.5));
        let e = eval.eval().unwrap_err();
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::EvaluationFailed));
        assert!(e.cause().is_some(), "the evaluation's error is the cause");
        assert_eq!(eval.values()[0][0], Vec3::new(0.0, 0.5, 0.0));
        assert_eq!(eval.values()[1][0], Vec3::ZERO);
        assert_eq!(eval.values()[0][1], Vec3::Y);
        assert!(eval.fails_eval.is_some());
        // at the same point the evaluator keeps the failed answer, and its cause
        let again = eval.eval().unwrap_err();
        assert_eq!(
            again.surface_failure(),
            Some(&SurfaceFailure::EvaluationFailedBefore)
        );
        assert_eq!(again.sm_status(), e.sm_status());
        let (first, repeated) = (e.cause().unwrap(), again.cause().unwrap());
        assert_eq!(repeated.to_string(), first.to_string());
        assert_eq!(again.is_defect(), e.is_defect());
        assert_eq!(again.is_refusal(), e.is_refusal());
        assert_eq!(again.is_port_failure(), e.is_port_failure());
        // a new point drops the failure and its cause
        eval.set_uv(Point2::new(0.25, 0.5));
        assert!(eval.fails_eval.is_none());
        assert!(!eval.flags()[3]);
    }

    #[test]
    fn merge_drops_tail() {
        assert_eq!(merge_double_arrays(&[], &[1.0, 2.0]), vec![1.0, 2.0]);
        assert_eq!(merge_double_arrays(&[1.0], &[]), vec![1.0]);
        // upstream stops when one array is exhausted
        assert_eq!(
            merge_double_arrays(&[0.0, 1.0], &[1.0, 2.0, 3.0]),
            vec![0.0, 1.0]
        );
        assert_eq!(merge_double_arrays(&[0.5], &[0.0, 1.0]), vec![0.0, 0.5]);
    }

    #[test]
    fn set_up_breaks_clamps() {
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let mut b = vec![-1.0, 0.5, 2.0];
        set_up_breaks(&mut b, &ivl).unwrap();
        assert_eq!(b, vec![0.0, 0.5, 1.0]);
        let mut b = vec![5.0, 6.0];
        set_up_breaks(&mut b, &ivl).unwrap();
        assert_eq!(b, vec![0.0, 1.0]);
        assert!(set_up_breaks(&mut Vec::new(), &ivl).is_err());
    }

    #[test]
    fn small_helpers() {
        assert!(is_even(4) && !is_even(3) && is_even(-2) && !is_even(-3));
        let p = map_uv(0.25, 0.5, OrientType::Opposite, -1.0, 1.0);
        assert_eq!(p, Vec2::new(0.5, 0.75));
        assert_eq!(convert_to_parameter_delta(Vec3::ZERO, Vec3::X), 0.0);
        assert_eq!(convert_to_parameter_delta(2.0 * Vec3::X, Vec3::X), 0.5);
        assert!(derivative_limit(Vec3::new(1.0, -3.0, 2.0)) > 0.0);
        assert_eq!(normal_limit(), 1.0e-8);
    }

    #[test]
    fn lift_matches_chain_rule_for_linear_curve() {
        let z = Vec3::ZERO;
        let d =
            lift_second_derivative(Vec3::new(1.0, 0.0, 0.0), z, Vec3::X, Vec3::Y, Vec3::Z, z, z);
        assert_eq!(d, Vec3::Z);
        let t = lift_third_derivative(
            Vec3::new(1.0, 1.0, 0.0),
            z,
            z,
            z,
            z,
            z,
            z,
            z,
            Vec3::X,
            z,
            z,
            Vec3::Y,
        );
        assert_eq!(t, Vec3::new(1.0, 1.0, 0.0));
    }

    #[test]
    fn scale_step_derivatives() {
        let mut d = vec![Vec3::new(1.0, 1.0, 1.0); 4];
        scale_step_angular_derivatives(&mut d, 1, 1, true, false).unwrap();
        let s = PI / 180.0;
        assert_eq!(d[0], Vec3::new(1.0, 1.0, 1.0));
        assert_eq!(d[2], Vec3::new(s, s, s));
        // mixed order 2 > min(1, 1): untouched
        assert_eq!(d[3], Vec3::new(1.0, 1.0, 1.0));
        assert!(scale_step_angular_derivatives(&mut d, 2, 2, true, true).is_err());
    }

    #[test]
    fn geometric_properties_of_cylinder_point() {
        // cylinder of radius 2 about z: S(u,v) = (2cos u, 2sin u, v) at u = 0
        let mut e = [[Vec3::UNDEF; 3]; 3];
        e[0][0] = Vec3::new(2.0, 0.0, 0.0);
        e[1][0] = Vec3::new(0.0, 2.0, 0.0);
        e[0][1] = Vec3::Z;
        e[1][1] = Vec3::ZERO;
        e[2][0] = Vec3::new(-2.0, 0.0, 0.0);
        e[0][2] = Vec3::ZERO;
        let g = evaluate_geometric(&mut e).unwrap();
        assert!(g.gaussian_curvature.abs() < 1e-12);
        let ks = [g.principle_curvature1, g.principle_curvature2];
        assert!(ks.iter().any(|k| (k.abs() - 0.5).abs() < 1e-12));
        // singular without normal
        let mut s = [[Vec3::ZERO; 3]; 3];
        assert_eq!(
            evaluate_geometric(&mut s).unwrap_err().surface_failure(),
            Some(&SurfaceFailure::SingularPoint)
        );
    }

    /// The derivative array of the sphere `S(u, v) = r (cos v cos u, cos v sin u, sin v)`
    /// at `(u, v)`, as [`evaluate_geometric`] reads it.
    fn sphere_eval(r: f64, u: f64, v: f64) -> [[Vec3; 3]; 3] {
        use crate::math::det::{cos, sin};
        let (su, cu, sv, cv) = (sin(u), cos(u), sin(v), cos(v));
        let mut e = [[Vec3::ZERO; 3]; 3];
        e[0][0] = Vec3::new(r * cv * cu, r * cv * su, r * sv);
        e[1][0] = Vec3::new(-r * cv * su, r * cv * cu, 0.0);
        e[0][1] = Vec3::new(-r * sv * cu, -r * sv * su, r * cv);
        e[2][0] = Vec3::new(-r * cv * cu, -r * cv * su, 0.0);
        e[1][1] = Vec3::new(r * sv * su, -r * sv * cu, 0.0);
        e[0][2] = Vec3::new(-r * cv * cu, -r * cv * su, -r * sv);
        e
    }

    /// #35102: every point of a sphere is an umbilic, `h * h == k` exactly, so its two
    /// principal curvatures are `1/r` (here `-1/r`: the second derivatives point against
    /// the outward normal `Su x Sv`) twice. Computed, `h * h - k` is rounding, a few ulps of
    /// `h * h` either side of zero; where it fell above zero its square root split the two
    /// by up to `2 sqrt(4 eps) |h|`, 7.5e-9 for `r = 4` at `(-3, -1.4)` on main. Now both
    /// read one value, the mean curvature `h`, within its own rounding of `-1/r` (a few
    /// ulps, bounded here by `1e-12` relative).
    #[test]
    fn a_sphere_reads_one_principal_curvature_at_every_point() {
        for r in [4.0_f64, 1.0, 0.3, 7.25, 250.0] {
            for i in 0..24 {
                for j in 0..24 {
                    let u = -3.0 + 0.25 * f64::from(i);
                    let v = -1.4 + 2.8 * f64::from(j) / 23.0;
                    let mut e = sphere_eval(r, u, v);
                    let g = evaluate_geometric(&mut e).unwrap();
                    let (k1, k2) = (g.principle_curvature1, g.principle_curvature2);
                    assert_eq!(k1, k2, "r {r} at ({u}, {v}): split {}", k1 - k2);
                    assert!(
                        (k1 * r + 1.0).abs() <= 1e-12,
                        "r {r} at ({u}, {v}): {k1} against {}",
                        -1.0 / r
                    );
                }
            }
        }
    }

    /// #35102 control: a genuine split well inside the old umbilic tolerance is kept. The
    /// spheroid `S(u, v) = (cos v cos u, cos v sin u, c sin v)` at `(0, 0)` has `E = 1`,
    /// `F = 0`, `G = c^2`, `L = N = -1`, `M = 0` against the normal `(1, 0, 0)`: principal
    /// curvatures `-1/c^2` (the meridian) and `-1` (the equator), a split of `1 - 1/c^2`.
    /// With `1/c^2 = 1 - s`, `s = 1e-6` and `s = 2e-7`, `h * h - k = (s/2)^2` (2.5e-13,
    /// 1e-14) stands well above the new zeroing bound `4 eps max(h^2, |k|)` (about 8.9e-16):
    /// the split stays, to the rounding of `h * h - k` (a few ulps of `h^2 ~ 1`, under 1e-15,
    /// at most 5% of 1e-14 under the square root: a bound of 5% on the split).
    #[test]
    fn a_near_umbilic_keeps_its_two_principal_curvatures() {
        for s in [1e-6_f64, 2e-7] {
            let c = 1.0 / (1.0 - s).sqrt();
            let mut e = [[Vec3::ZERO; 3]; 3];
            e[0][0] = Vec3::new(1.0, 0.0, 0.0);
            e[1][0] = Vec3::new(0.0, 1.0, 0.0);
            e[0][1] = Vec3::new(0.0, 0.0, c);
            e[2][0] = Vec3::new(-1.0, 0.0, 0.0);
            e[1][1] = Vec3::ZERO;
            e[0][2] = Vec3::new(-1.0, 0.0, 0.0);
            let g = evaluate_geometric(&mut e).unwrap();
            let split = g.principle_curvature1 - g.principle_curvature2;
            assert!((split - s).abs() <= 0.05 * s, "{s}: split {split}");
            assert!(
                (g.principle_curvature2 + 1.0).abs() <= 0.05 * s,
                "{s}: {g:?}"
            );
            assert!(
                (g.principle_curvature1 + 1.0 - s).abs() <= 0.05 * s,
                "{s}: {g:?}"
            );
        }
    }

    /// `TestSmPrincipalDirectionPairing` (`SM_API_test`, `TestSmGeneral.cpp`): curvatures 1
    /// and 0 with directions (5,-12,0)/13 and (12,5,0)/13 on a skewed UV frame.
    #[test]
    fn principal_direction_pairing() {
        let mut e = [[Vec3::ZERO; 3]; 3];
        e[1][0] = Vec3::new(1.0, 0.0, 0.0);
        e[0][1] = Vec3::new(1.0, 1.0, 0.0);
        e[2][0] = Vec3::new(0.0, 0.0, 25.0 / 169.0);
        e[1][1] = Vec3::new(0.0, 0.0, -35.0 / 169.0);
        e[0][2] = Vec3::new(0.0, 0.0, 49.0 / 169.0);
        let g = evaluate_geometric(&mut e).unwrap();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12;
        assert!(close(g.gaussian_curvature, 0.0) && close(g.normal_curvature, 0.5));
        assert!(close(g.principle_curvature1, 1.0) && close(g.principle_curvature2, 0.0));
        let same = |a: Vec3, b: Vec3| (a.dot(b).abs() - 1.0).abs() <= 1e-12;
        assert!(same(
            g.principle_curvature_vector1,
            Vec3::new(5.0 / 13.0, -12.0 / 13.0, 0.0)
        ));
        assert!(same(
            g.principle_curvature_vector2,
            Vec3::new(12.0 / 13.0, 5.0 / 13.0, 0.0)
        ));
        assert!(close(
            g.principle_curvature_vector1
                .cross(g.principle_curvature_vector2)
                .z,
            1.0
        ));
    }

    #[test]
    fn point_type_keeps_upstream_bug() {
        let mut uu = SurfaceSideType::On;
        let t = compute_surface_point_type(Vec3::Z, Vec3::Z, -Vec3::Z, Some(&mut uu), true);
        assert_eq!(t, LocalSurfaceType::Hyperbolic);
        assert_eq!(uu, SurfaceSideType::Below);
        let t = compute_surface_point_type(Vec3::Z, Vec3::Z, Vec3::X, Some(&mut uu), false);
        assert_eq!(t, LocalSurfaceType::Cylindrical);
        assert_eq!(uu, SurfaceSideType::Above);
    }

    #[test]
    fn drop_vectors_basis() {
        let r = drop_vectors(Vec3::X, 2.0 * Vec3::Y, &[Vec3::new(3.0, 4.0, 5.0)]).unwrap();
        assert_eq!(r, vec![Vec2::new(3.0, 2.0)]);
        let r = drop_vectors(Vec3::ZERO, Vec3::Y, &[Vec3::X, Vec3::Y]).unwrap();
        assert_eq!(r, vec![Vec2::new(0.0, 0.0); 2]);
        // parallel tangents: no normal
        assert_eq!(
            drop_vectors(Vec3::X, 2.0 * Vec3::X, &[Vec3::Y])
                .unwrap_err()
                .surface_failure(),
            Some(&SurfaceFailure::SingularPoint)
        );
    }

    #[test]
    fn surface_dispatch() {
        let k = &Kernel::default();
        let mut s = bilinear();
        assert_eq!(s.type_code(), B_SPLINE_SURFACE_TYPE);
        assert!(s.is_kind_of(TYPE).unwrap());
        assert!(s.owner().is_none());
        let d = s.natural_uv_domain_if_built();
        assert_eq!(s.step_uv_domain().min(), d.min());
        assert_eq!(s.degree(SurfParamType::U), 1);
        let p = s.evaluate_point(k, Point2::new(1.0, 1.0)).unwrap();
        assert!((p - Vec3::new(2.0, 3.0, 1.0)).length() < 1e-12);
        let ev = s
            .evaluate(k, Point2::new(0.5, 0.5), 1, 1, EvaluateFlags::default())
            .unwrap();
        assert_eq!(ev.len(), 2);
        assert!(s
            .drop_point_fast::<ObjectRef2>(
                &Kernel::default(),
                &d,
                SolverOperation::Minimize,
                Vec3::ZERO,
                None,
                0.0,
                None,
                SolutionRequested::All
            )
            .is_err());
        s.swap_uv(&Kernel::default()).unwrap();
        let (a, b) = s
            .split_at(&Kernel::default(), 0.5, SurfParamType::U)
            .unwrap();
        assert!(a.natural_uv_domain_if_built().u_max() <= 0.5 + 1e-12);
        assert!(b.natural_uv_domain_if_built().u_min() >= 0.5 - 1e-12);
        assert_eq!(
            s.convert_uv_from_step_to_nurbs(&Kernel::default(), Point2::new(0.1, 0.2))
                .unwrap(),
            Point2::new(0.1, 0.2)
        );
        assert_eq!(
            base_copy().unwrap_err().surface_failure(),
            Some(&SurfaceFailure::UnsupportedSurfaceKind)
        );
        assert_eq!(base_degree(), 1001);
        assert_eq!(base_natural_uv_domain().max(), Point2::new(0.0, 0.0));
    }

    #[test]
    fn read_from_db_unported_types() {
        let mut db = DatabaseReader::default();
        // the offset surface and the sphere are both read now (#62, #100): an empty
        // stream fails in their readers, not with Unported
        for ty in [OFFSET_SURFACE_TYPE, SPHERE_TYPE] {
            let e = Surface::read_from_db(&Kernel::default(), ty, &mut db, 1).unwrap_err();
            assert!(!e.is_unported());
        }
        // a plane is read (an empty stream fails without Unported)
        let e = Surface::read_from_db(&Kernel::default(), PLANE_TYPE, &mut db, 1).unwrap_err();
        assert!(!e.is_unported());
        let e = Surface::read_from_db(&Kernel::default(), 12345, &mut db, 1).unwrap_err();
        assert!(!e.is_unported());
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::UnknownSurfaceType { code: 12345 })
        );
    }

    #[test]
    fn surface_eval_is_lazy() {
        let k = &Kernel::default();
        let s = bilinear();
        let mut ev = SurfaceEval::with_uv(k, Some(&s), 0.5, 0.5);
        assert_eq!(ev.flags(), [false; 4]);
        ev.eval().unwrap();
        assert!(ev.flags()[0]);
        assert!(!ev.values()[2][2].is_initialized());
        ev.set_uv_coords(0.5, 0.5);
        assert!(ev.flags()[0]);
        ev.set_uv(Point2::new(0.25, 0.5));
        assert!(!ev.flags()[0]);
        let mut none = SurfaceEval::new(k, None);
        let e = none.eval().unwrap_err();
        assert_eq!(e.surface_failure(), Some(&SurfaceFailure::NoSurfaceGiven));
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
    }

    #[test]
    fn deriv_surf_definition_checks() {
        let d = DerivSurfDefinition::default();
        let mut list = AssertArray::new();
        assert!(d.assert_valid(Some(&mut list), ObjectKey(1)).unwrap());
        assert!(list.is_empty());
        assert!(d.is_from_surface_boundary_curve());
        assert_eq!(d.num_derivs(), 2);
        let bad = DerivSurfDefinition {
            num_samples: 0,
            start_angle_deg: 400.0,
            curvature_type: CurvatureType::G2FromCurve,
            ..DerivSurfDefinition::default()
        };
        assert!(!bad.assert_valid(Some(&mut list), ObjectKey(1)).unwrap());
        assert_eq!(list.len(), 4);
    }

    #[test]
    fn cross_sections() {
        let d = DerivSurfDefinition::default();
        let pos = [Vec3::ZERO, Vec3::X];
        let d1 = [Vec3::Z, Vec3::Z];
        let v = CrossSectionValues {
            start_pos: &pos,
            start_1st_derivs: &d1,
            ..CrossSectionValues::default()
        };
        let c = d.create_cross_section_curves(&v).unwrap();
        assert_eq!(c.len(), 2);
        let bad = CrossSectionValues {
            start_pos: &pos,
            start_1st_derivs: &d1[..1],
            ..CrossSectionValues::default()
        };
        assert_eq!(
            d.create_cross_section_curves(&bad)
                .unwrap_err()
                .surface_failure(),
            Some(&SurfaceFailure::CrossSectionValuesDisagree)
        );
    }

    /// A tree no surface cache owns, and a cache's tree built without a surface handle,
    /// are the caller's.
    #[test]
    fn original_surface_names_the_callers_tree() {
        let node = TreeNode::<u32>::new();
        let free = Tree::<u32>::new(None);
        assert_eq!(
            original_surface(&free, &node)
                .unwrap_err()
                .surface_failure(),
            Some(&SurfaceFailure::TreeNotOfSurfaceCache)
        );
        let cache = Tree::<u32>::new(Some(TreeOwner::SurfaceCache));
        assert_eq!(
            original_surface(&cache, &node)
                .unwrap_err()
                .surface_failure(),
            Some(&SurfaceFailure::CacheWithoutSurfaceHandle)
        );
    }

    /// An outcome gives back the status it was made from, for every number a goldens runner
    /// writes into a drop record (0 to 1100), the named statuses, both sides of them and the
    /// extremes; a record no drop wrote reads as the stop `Unrecorded`, a dropped one as no
    /// stop (RFC 0024 §8.4).
    #[test]
    fn a_drop_outcome_gives_back_the_status_it_was_made_from() {
        for status in (-2..=1200).chain([i32::MIN, i32::MAX]) {
            let outcome = DropOutcome::from_status(status);
            assert_eq!(outcome.status(), status, "{outcome:?}");
            assert_eq!(
                outcome.stop().map(DropStop::status),
                (status != crate::error::SM_SUCCESS).then_some(status),
                "{outcome:?}"
            );
        }
        assert_eq!(
            DropOutcome::from_status(crate::error::SM_SUCCESS),
            DropOutcome::Dropped
        );
        assert_eq!(DropOutcome::from_status(SM_ERR_UNKNOWN), DropOutcome::Unset);
        assert_eq!(
            DropOutcome::from_status(crate::error::SM_ERR_OUTSIDE_OF_DOMAIN),
            DropOutcome::Stopped(DropStop::OutsideDomain)
        );
        assert_eq!(DropOutcome::Unset.stop(), Some(DropStop::Unrecorded));
    }

    #[test]
    fn drop_curve_fail_record() {
        let mut f: DropCurveFail<ObjectRef2> = DropCurveFail::default();
        assert!(f.is_un_init());
        let knots = [0.0, 1.0];
        f.set(&DropCurveFailArgs {
            outcome: DropOutcome::Stopped(DropStop::Step(1001)),
            from_call: 1,
            knots: Some(&knots),
            ..DropCurveFailArgs::default()
        });
        assert!(!f.is_un_init());
        assert_eq!(f.knots, knots.to_vec());
        let mut g = DropCurveFail::default();
        g.assign(&f);
        assert_eq!(g.outcome, DropOutcome::Stopped(DropStop::Step(1001)));
        f.un_init();
        assert!(f.is_un_init() && f.knots.is_empty());
    }

    #[test]
    fn lsi_branch_test() {
        let mut tree: Tree<ObjectRef2> = Tree::new_spatial(&Extent3d::from_points(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
        ));
        let node = TreeNode {
            bbox: Extent3d::from_points(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0)),
            ..tree.nodes()[0]
        };
        let id: NodeId = tree.add_node(node);
        let mut solver = LsiGlobalSolver {
            seam_memo: crate::makepad_seam_memo::SeamMemo::default(),
            base: GlobalSolver::with_tree(&tree, 3),
            surface: None,
            uv_domain: Extent2d::new(),
            line_point: Vec3::new(0.5, 0.5, -5.0),
            line_vector: Vec3::Z,
            line_interval: None,
            ray_fire: false,
            distance_tolerance: 1e-6,
            surface_cache: None,
            modes: None,
            face_queries: None,
            face_cache: None,
            kernel: &Kernel::default(),
        };
        let mut branch: Branch = Default::default();
        branch[0] = Some(id);
        assert!(solver.may_contain_answers(&branch).unwrap());
        solver.line_point = Vec3::new(5.0, 5.0, 0.0);
        assert!(!solver.may_contain_answers(&branch).unwrap());
        // no surface cache to read the node patch from
        assert!(solver.local_solve(&branch).is_err());
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ObjectRef2;
    impl SolutionObject for ObjectRef2 {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Surface
        }
    }

    /// An analytic inversion answers with its cause: the point is off the surface, or
    /// outside a surface of revolution's sweep. A failure of another cause that records
    /// the same status is no answer.
    #[test]
    fn step_inversion_answered_matches_the_inversions_answer() {
        use crate::error::intersect::IntersectFailure;
        use crate::error::primitive::PrimitiveFailure;
        for answer in [
            SurfaceFailure::PointOffSurface,
            SurfaceFailure::PointOutsideSweep,
        ] {
            let e = SolidError::surface("surface::x", answer);
            assert!(Surface::step_inversion_answered::<()>(&Err(e)));
        }
        let same_status = [
            SolidError::intersect("surface::x", IntersectFailure::SeamJumpNotSnapped),
            SolidError::primitive(
                "surface::x",
                PrimitiveFailure::HelixDeviates {
                    deviation: 1e-3,
                    tolerance: 1e-6,
                },
            ),
        ];
        for other in same_status {
            assert!(
                !Surface::step_inversion_answered::<()>(&Err(other.clone())),
                "{other:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
