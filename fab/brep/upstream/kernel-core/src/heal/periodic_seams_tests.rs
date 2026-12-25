
    use super::*;
    use crate::mass::integrator::properties::face_area;
    use crate::primitive::api_primitives::{
        create_box, create_cylinder, create_partial_cone, create_partial_cylinder,
        create_partial_sphere, create_partial_torus, create_torus, create_torus_surface,
    };
    use crate::primitive::api_trim_ops::trim_surface_with_3d_curves;
    use crate::topology::brep::p3::edit_brep;
    use crate::topology::brep::validation::{check_brep, CheckLevel};

    fn tolerance_snapshot(b: &Brep) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let f_tols = b
            .face_list()
            .iter()
            .filter_map(|&f| b.face(f).ok().map(|r| r.tolerance))
            .collect();
        let e_tols = b
            .edge_list()
            .iter()
            .filter_map(|&e| b.edge(e).ok().map(|r| r.tolerance))
            .collect();
        let v_tols = b
            .vertex_list()
            .iter()
            .filter_map(|&v| b.vertex(v).ok().map(|r| r.tolerance))
            .collect();
        (f_tols, e_tols, v_tols)
    }

    fn max_tol(tols: &(Vec<f64>, Vec<f64>, Vec<f64>)) -> f64 {
        tols.0
            .iter()
            .chain(tols.1.iter())
            .chain(tols.2.iter())
            .copied()
            .fold(0.0, f64::max)
    }

    fn assert_heals_cleanly(k: &mut Kernel, b: &mut Brep) -> PeriodicSeamHealed {
        let before = check_brep(k, b, CheckLevel::Level2).unwrap();
        let before_count = before.failures().count();
        assert!(
            before_count > 0,
            "expected failing seam check before healing"
        );
        let max_before = max_tol(&tolerance_snapshot(b));

        let healed = heal_periodic_seams(k, b).unwrap();
        assert!(
            healed.refused_faces.is_empty(),
            "unexpected refused faces: {:?}",
            healed.refused_faces
        );
        assert!(
            !healed.healed_faces.is_empty(),
            "expected at least one healed face"
        );

        let max_after = max_tol(&tolerance_snapshot(b));
        assert!(
            max_after <= max_before + EFF_ZERO,
            "tolerance grew: before={max_before}, after={max_after}"
        );

        let after = check_brep(k, b, CheckLevel::Level2).unwrap();
        let msgs: Vec<String> = after.failures().map(|r| format!("{r:?}")).collect();
        assert!(
            msgs.is_empty(),
            "expected 0 failures after heal, got: {msgs:?}"
        );
        healed
    }

    fn introduce_near_miss_seam(
        k: &mut Kernel,
        b: &mut Brep,
        dir: SurfParamType,
        angle: f64,
        tol: f64,
    ) {
        let faces: Vec<FaceId> = b.face_list().to_vec();
        edit_brep(k, b, |k, b, scope| {
            brep_p2::set_tolerance(k, b, tol, true, false)?;
            for f in faces {
                let Some(surface) = b.face(f)?.surface.clone() else {
                    continue;
                };
                if matches!(
                    surface.kind(),
                    SurfaceKind::Cone(_)
                        | SurfaceKind::Sphere(_)
                        | SurfaceKind::Torus(_)
                        | SurfaceKind::BSpline(_)
                ) {
                    if let Some(rotated) = reframe_surface_to(k, b, f, &surface, dir, angle)? {
                        replace_surface_and_trims(k, b, scope.env, f, rotated)?;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn clean_box_needs_no_seam_healing() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let healed = heal_periodic_seams(&mut k, &mut b).unwrap();
        assert!(healed.healed_faces.is_empty());
        assert!(healed.refused_faces.is_empty());
        let report = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert_eq!(report.failures().count(), 0);
    }

    #[test]
    fn partial_cylinder_near_miss_seam_heals() {
        let mut k = Kernel::default();
        let mut b = create_partial_cylinder(&mut k, Point3::ZERO, 10.0, 20.0, 15.0, 195.0).unwrap();
        // Place seam 0.0005 rad (~0.005 mm on R=10) outside the 15 deg edge, inside tol=0.02.
        let seam_angle = 15.0_f64.to_radians() - 0.0005;
        introduce_near_miss_seam(&mut k, &mut b, SurfParamType::U, seam_angle, 0.02);
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn partial_cone_near_miss_seam_heals() {
        let mut k = Kernel::default();
        let mut b =
            create_partial_cone(&mut k, Point3::ZERO, 12.0, 6.0, 15.0, 20.0, 200.0).unwrap();
        let seam_angle = 20.0_f64.to_radians() - 0.0005;
        introduce_near_miss_seam(&mut k, &mut b, SurfParamType::U, seam_angle, 0.02);
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn partial_sphere_near_miss_seam_heals() {
        let mut k = Kernel::default();
        let mut b = create_partial_sphere(&mut k, Point3::ZERO, 10.0, 25.0, 205.0).unwrap();
        let seam_angle = 25.0_f64.to_radians() - 0.0005;
        introduce_near_miss_seam(&mut k, &mut b, SurfParamType::U, seam_angle, 0.02);
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn partial_torus_near_miss_u_seam_heals() {
        let mut k = Kernel::default();
        let mut b = create_partial_torus(&mut k, Point3::ZERO, 20.0, 5.0, 30.0, 210.0).unwrap();
        let seam_angle = 30.0_f64.to_radians() - 0.0004;
        introduce_near_miss_seam(&mut k, &mut b, SurfParamType::U, seam_angle, 0.02);
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn partial_torus_v_near_miss_tube_seam_heals() {
        let mut k = Kernel::default();
        let mut b = create_partial_torus(&mut k, Point3::ZERO, 20.0, 5.0, 30.0, 210.0).unwrap();
        // Shift V tube seam by 0.0005 rad (~0.0025 mm on r=5) off the circular end-cap vertices.
        introduce_near_miss_seam(&mut k, &mut b, SurfParamType::V, 0.0005, 0.02);
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert!(!healed.healed_faces.is_empty());
    }

    #[test]
    fn full_torus_deleted_v_seam_edge_heals() {
        let mut k = Kernel::default();
        let mut b = create_torus(&mut k, Point3::ZERO, 20.0, 5.0).unwrap();
        edit_brep(&mut k, &mut b, |k, b, scope| {
            let faces: Vec<FaceId> = b.face_list().to_vec();
            let mut del_env = brep_p4::DeleteEnv::from_notify(scope.env);
            'outer: for f in faces {
                let edges = fp4::edges(b, f, None, false, None)?;
                let seam_edges: Vec<EdgeId> = edges
                    .into_iter()
                    .filter(|&e| matches!(edge::face_on_both_sides(b, e, f), Ok(true)))
                    .collect();
                if let Some(surface) = b.face(f)?.surface.as_ref() {
                    let domain = surface.natural_uv_domain_with_nurb(k)?;
                    if let Some(e_v) = find_seam_edge_in_dir(
                        k,
                        b,
                        f,
                        surface,
                        &seam_edges,
                        SurfParamType::V,
                        &domain,
                    )? {
                        brep_p4::delete_edge(k, b, &mut del_env, e_v, Some(f))?;
                        break 'outer;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn partial_bspline_cylinder_near_miss_seam_heals() {
        let mut k = Kernel::default();
        let mut b = create_partial_cylinder(&mut k, Point3::ZERO, 10.0, 20.0, 15.0, 195.0).unwrap();
        let faces: Vec<FaceId> = b.face_list().to_vec();
        edit_brep(&mut k, &mut b, |k, b, scope| {
            brep_p2::set_tolerance(k, b, 0.02, true, false)?;
            for f in faces {
                let Some(surface) = b.face(f)?.surface.clone() else {
                    continue;
                };
                if let SurfaceKind::Cone(cone) = surface.kind() {
                    let (origin, x, y) = cone.rev.position.canonical();
                    let z = x.cross(y);
                    // Put the closed B-spline seam 0.0005 rad (~0.005 mm) inside the 15 deg edge.
                    let seam_angle = 15.0_f64.to_radians() + 0.0005;
                    let (nx, ny) = rotate_axes(x, y, z, seam_angle);
                    let mut full = Cone::new_cylinder_bounded(
                        origin, nx, ny, 10.0, 0.0, 360.0, 20.0, false, false, false,
                    );
                    full.make_nurb(k)?;
                    let bs_surf = Surface::from(full.rev.base().clone());
                    replace_surface_and_trims(k, b, scope.env, f, bs_surf)?;
                }
            }
            Ok(())
        })
        .unwrap();
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn full_cylinder_misaligned_seam_edge_heals() {
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Point3::ZERO, 10.0, 20.0).unwrap();
        // Shift seam 0.0005 rad away from its seam edge and raise face tol to 0.02.
        introduce_near_miss_seam(&mut k, &mut b, SurfParamType::U, 0.0005, 0.02);
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
    }

    #[test]
    fn full_cylinder_deleted_seam_edge_heals() {
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Point3::ZERO, 10.0, 20.0).unwrap();
        edit_brep(&mut k, &mut b, |k, b, scope| {
            let faces: Vec<FaceId> = b.face_list().to_vec();
            let mut del_env = brep_p4::DeleteEnv::from_notify(scope.env);
            'outer: for f in faces {
                let edges = fp4::edges(b, f, None, false, None)?;
                for e in edges {
                    if edge::face_on_both_sides(b, e, f)? {
                        brep_p4::delete_edge(k, b, &mut del_env, e, Some(f))?;
                        break 'outer;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
        let healed = assert_heals_cleanly(&mut k, &mut b);
        assert_eq!(healed.healed_faces.len(), 1);
        assert_eq!(healed.healed_faces[0].kind, SeamHealKind::SplitAtSeam);
    }

    #[test]
    fn gaps_in_period_handles_wrap_around_and_multiple_intervals() {
        let gaps = gaps_in_period(&[[6.0, 6.4], [1.0, 2.0]], 0.0, TAU);
        assert!(!gaps.is_empty());
        // Widest gap is [2.0, 6.0], width 4.0, mid 4.0.
        assert!((gaps[0].0 - 4.0).abs() < 1e-12);
        assert!((gaps[0].1 - 4.0).abs() < 1e-12);
        // Second gap is [0.4..1.0] (since 6.4 mod TAU ~= 0.1168), width ~ 0.8832.
        assert_eq!(gaps.len(), 2);
    }

    #[test]
    fn reseam_bspline_preserves_cylinder_geometry() {
        let k = Kernel::default();
        let cyl = Cone::new_cylinder_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        let mut cyl = cyl;
        cyl.make_nurb(&k).unwrap();
        let bs = cyl.rev.base().clone();
        let reseamed = reseam_bspline(&k, &bs, SurfParamType::U, 2.0)
            .unwrap()
            .unwrap();
        let dom = reseamed.natural_uv_domain_with_nurb(&k).unwrap();
        assert!(
            reseamed
                .is_closed(&k, &dom, SurfParamType::U, None, false)
                .unwrap()
                .0
        );
        let pt = reseamed
            .evaluate_point(&k, dom.evaluate(0.25, 0.5))
            .unwrap();
        assert!((det::hypot(pt.x, pt.y) - 5.0).abs() < 1e-10);
        assert!((pt.z - 5.0).abs() < 1e-10);
    }

    #[test]
    fn rotate_axes_keeps_orthonormal_right_handed_frame() {
        let (nx, ny) = rotate_axes(Vec3::X, Vec3::Y, Vec3::Z, 1.234);
        assert!((nx.length() - 1.0).abs() < 1e-14);
        assert!((ny.length() - 1.0).abs() < 1e-14);
        assert!(nx.dot(ny).abs() < 1e-14);
        assert!((nx.cross(ny) - Vec3::Z).length() < 1e-14);
    }

    #[test]
    fn trim_hull_within_domain_rejects_spline_dipping_outside_domain() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOZ};
        use crate::nurbs::nurbs_crv::allocate_nurb_curve;

        let mut cur = allocate_nurb_curve(2, 2, 5).unwrap();
        let cpts = cur.cpts_mut();
        cpts[0] = CPoint::new(0.5, 0.5, NOZ, NOW);
        cpts[1] = CPoint::new(0.05, 0.5, NOZ, NOW);
        cpts[2] = CPoint::new(2.0, 0.5, NOZ, NOW);
        cur.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let trim = Curve::from(BSplineCurve::from_nurb(cur, 2, false));
        let dom = Extent2d::from_bounds(0.2, 0.0, 3.0, 1.0);
        assert!(!trim_hull_within_domain(&trim, &dom, false, false).unwrap());
        assert!(trim_hull_within_domain(&trim, &dom, true, false).unwrap());
    }

    #[test]
    fn reseam_bspline_refuses_non_identical_seam_rows() {
        let k = Kernel::default();
        let mut cyl = Cone::new_cylinder_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let mut bs = cyl.rev.base().clone();
        bs.make_nurb().unwrap();
        if let Ok(nurb) = bs.get_or_create_gw_nurb() {
            let n = nurb.n();
            if let Ok(pt) = nurb.cpt_mut(n, 0) {
                pt.x += 1e-6;
            }
        }
        assert!(reseam_bspline(&k, &bs, SurfParamType::U, 2.0)
            .unwrap()
            .is_none());
    }

    #[test]
    fn carry_reframed_definition_drops_uncertified_round_after_reseam() {
        use crate::blend::fillet_exact::class::ClassInputs;
        use crate::geom::vector2d::Point2;
        use crate::math::Vec2;
        use crate::surface::plane::Plane;
        use crate::surface::procedural_blend::chamfer::{ChamferDefinition, ChamferSize};
        use crate::surface::procedural_blend::exact::ExactRound;

        let k = Kernel::default();
        let p_dom = Extent2d::from_points(Point2::new(-2.0, -2.0), Point2::new(2.0, 2.0));
        let make_plane = |origin, along| {
            let mut plane = Plane::new(origin, along, Vec3::Z, Vec2::new(1.0, 1.0), &p_dom);
            plane.make_nurb().unwrap();
            Surface::from(plane)
        };
        let ray = Vec3::new(0.6, 0.8, 0.0);
        let s0 = make_plane(Vec3::ZERO, Vec3::X);
        let s1 = make_plane(Vec3::ZERO, ray);
        let wedge = det::acos(0.6);
        let d0 = 1.0;
        let d1 = 0.25;
        let centre = Point3::new(d0, (d1 - d0 * ray.x) / ray.y, 0.0);
        let foot1 = ray * d1;
        let size = ChamferDefinition::new(ChamferSize::Distances([d0, d1]), wedge).unwrap();
        let inputs = ClassInputs {
            uv: [Point2::new(d0, 0.0), Point2::new(d1, 0.0)],
            offsets: [-centre.y, (centre - foot1).dot(ray.cross(Vec3::Z))],
            centre,
            tol: 1e-8,
            ball_on_collapsed: false,
            radii_can_change: false,
        };
        let def = ExactRound::chord(&k, [&s0, &s1], size, None, inputs).unwrap();

        let mut cyl = Cone::new_cylinder_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let bs = cyl.rev.base().clone();
        let reseamed = reseam_bspline(&k, &bs, SurfParamType::U, 2.0)
            .unwrap()
            .unwrap();
        let mut orig = Surface::from(bs);
        orig.set_exact_round(Some(def));
        let carried = orig.carry_reframed_definition(&k, reseamed).unwrap();
        assert!(carried.procedural_definition().is_none());
    }

    /// Half a torus (R 20, r 5) whose U and V seam edges both lie just off its surface's seams,
    /// on a B-spline whose tube ends `gap` mm past its start; its torus face.
    fn torus_with_a_tube_gap(k: &mut Kernel, gap: f64) -> (Brep, FaceId) {
        let mut torus = create_partial_torus(k, Point3::ZERO, 20.0, 5.0, 30.0, 210.0).unwrap();
        // Shift U seam to 30 deg - 0.0004 rad so U needs healing, and shift V tube seam by
        // 0.0005 rad too so both U and V need seam repair.
        introduce_near_miss_seam(
            k,
            &mut torus,
            SurfParamType::U,
            30.0_f64.to_radians() - 0.0004,
            0.02,
        );
        introduce_near_miss_seam(k, &mut torus, SurfParamType::V, 0.0005, 0.02);
        // Replace the torus surface with a BSpline whose V seam rows differ by `gap` (V still
        // flags as periodic, but an exact V reseam refuses it), keeping U exact.
        let tf = torus
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                matches!(
                    torus.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Torus(_))
                )
            })
            .unwrap();
        let surf = torus.face(tf).unwrap().surface.clone().unwrap();
        let SurfaceKind::Torus(mut tor) = surf.into_kind() else {
            panic!("expected torus");
        };
        tor.make_nurb(k).unwrap();
        let mut bs = tor.base.base().clone();
        bs.make_nurb().unwrap();
        if let Ok(nurb) = bs.get_or_create_gw_nurb() {
            let m = nurb.m();
            for i in 0..=nurb.n() {
                if let Ok(pt) = nurb.cpt_mut(i, m) {
                    pt.z += gap;
                }
            }
        }
        assert!(bs.closes_within(SurfParamType::U, 0.0).unwrap());
        assert_eq!(bs.closes_within(SurfParamType::V, 0.0).unwrap(), gap == 0.0);
        edit_brep(k, &mut torus, |k, b, scope| {
            replace_surface_and_trims(k, b, scope.env, tf, Surface::from(bs))
        })
        .unwrap();
        assert_eq!(
            face_seam_problem_dirs(
                k,
                &torus,
                tf,
                &mut CurveOnClassifyCache::default(),
                &mut None,
            )
            .unwrap(),
            Some(SurfParamType::Both)
        );
        (torus, tf)
    }

    /// A tube that ends a rounding error past its start is healed as the exactly closed one is.
    /// The check read that gap as a step of the control net turning back, so each split of the
    /// face counted as one more failure and the repair was refused. The faces are valid and
    /// have the half torus's area, 2 pi^2 R r, less the 0.0022 mm^2 the repair of the closed
    /// tube loses too.
    #[test]
    fn a_tube_a_rounding_error_from_closed_heals_as_a_closed_one() {
        let exact = 2.0 * PI * PI * 20.0 * 5.0;
        let mut closed = None;
        for gap in [0.0, 1e-11, -1e-11, 1e-9] {
            let mut k = Kernel::default();
            let (mut torus, tf) = torus_with_a_tube_gap(&mut k, gap);
            let healed = heal_periodic_seams(&mut k, &mut torus).unwrap();
            assert!(healed.refused_faces.is_empty(), "{gap:e}: {healed:?}");
            assert_eq!(healed.healed_faces.len(), 1, "{gap:e}: {healed:?}");
            assert_eq!(healed.created_faces.len(), 3, "{gap:e}: {healed:?}");
            let (faces, edges) = (torus.face_list().to_vec(), torus.edge_list().to_vec());
            let check =
                check_brep_local(&mut k, &mut torus, CheckLevel::Level2, &faces, &edges).unwrap();
            assert_eq!(check.failures().count(), 0, "{gap:e}");
            let mut area = 0.0;
            for f in std::iter::once(tf).chain(healed.created_faces.iter().map(|c| c.0)) {
                area += face_area(&k, &mut torus, f, 1e-9).unwrap();
            }
            assert!((area - exact).abs() < 0.005, "{gap:e}: {area} vs {exact}");
            let closed = *closed.get_or_insert(area);
            assert!((area - closed).abs() < 1e-6, "{gap:e}: {area} vs {closed}");
        }
    }

    /// A patch of a torus (R 20, r 5) with a side 0.015 mm inside each seam of its B-spline
    /// surface, under the 0.02 mm tolerance of its edges, so both seams need repair; its tube
    /// ends 1e-11 mm past its start. The U seam can be moved off the patch. The V seam cannot,
    /// as its rows do not close exactly, and no side crosses it, so there is nothing to split.
    fn torus_patch_beside_both_seams(k: &mut Kernel) -> (Brep, FaceId) {
        let mut torus = create_torus_surface(k, Point3::ZERO, 20.0, 5.0).unwrap();
        torus.make_nurb(k).unwrap();
        let mut bs = torus.base.base().clone();
        bs.make_nurb().unwrap();
        let nurb = bs.get_or_create_gw_nurb().unwrap();
        let m = nurb.m();
        for i in 0..=nurb.n() {
            nurb.cpt_mut(i, m).unwrap().z += 1e-11;
        }
        let surface = Surface::from(bs);
        let d = surface.natural_uv_domain_with_nurb(k).unwrap();
        // The turn is four quadratic quarters, each with the speed sqrt(2) r at its ends.
        let inside = |radius: f64| 0.015 / (4.0 * std::f64::consts::SQRT_2 * radius);
        let (u_len, v_len) = (d.max.x - d.min.x, d.max.y - d.min.y);
        let part = Extent2d {
            min: Point2::new(
                d.min.x + inside(25.0) * u_len,
                d.min.y + inside(5.0) * v_len,
            ),
            max: Point2::new(d.min.x + 0.4 * u_len, d.min.y + 0.3 * v_len),
        };
        let side = |dir, at, back| {
            let mut c = surface
                .create_iso_parametric_curve(k, dir, at, 0.0, Some(&part), false)
                .unwrap()
                .curve;
            if back {
                let ivl = c.natural_interval();
                c.reverse_parameterization(k, &ivl).unwrap();
            }
            c
        };
        let sides = vec![
            side(SurfParamType::V, part.min.y, false),
            side(SurfParamType::U, part.max.x, false),
            side(SurfParamType::V, part.max.y, true),
            side(SurfParamType::U, part.min.x, true),
        ];
        let mut b = trim_surface_with_3d_curves(k, surface, &[4], sides).unwrap();
        edit_brep(k, &mut b, |k, b, _| {
            brep_p2::set_tolerance(k, b, 0.02, true, false)
        })
        .unwrap();
        let f = b.face_list()[0];
        (b, f)
    }

    fn problem_dirs(k: &Kernel, b: &Brep, f: FaceId) -> Option<SurfParamType> {
        face_seam_problem_dirs(k, b, f, &mut CurveOnClassifyCache::default(), &mut None).unwrap()
    }

    /// The patch's U seam is repaired before its V seam is refused, and nothing of the U repair
    /// is kept: the face needs both again.
    #[test]
    fn refused_v_repair_rolls_back_u_edit_and_heals_other_face() {
        let mut k = Kernel::default();
        let (patch, pf) = torus_patch_beside_both_seams(&mut k);
        assert_eq!(problem_dirs(&k, &patch, pf), Some(SurfParamType::Both));
        let (mut alone, map) = brep_copy_mapped(&mut k, &patch).unwrap();
        let Some(EntityRef::Face(af)) = map.get_at(Some(EntityRef::Face(pf))).unwrap() else {
            panic!("expected the patch's face")
        };
        let u = heal_face_direction(&mut k, &mut alone, af, SurfParamType::U, Plans::All).unwrap();
        assert_eq!(u, Ok((SeamHealKind::MovedSeam, Vec::new())));
        assert_eq!(problem_dirs(&k, &alone, af), Some(SurfParamType::V));

        let mut cyl = create_partial_cylinder(
            &mut k,
            Point3::new(100.0, 0.0, 0.0),
            10.0,
            20.0,
            15.0,
            195.0,
        )
        .unwrap();
        let seam_angle = 15.0_f64.to_radians() - 0.0005;
        introduce_near_miss_seam(&mut k, &mut cyl, SurfParamType::U, seam_angle, 0.02);

        let mut combined =
            crate::boolean::api_brep::combine_disjoint_breps(&mut k, vec![patch, cyl]).unwrap();
        let faces_before = combined.face_list().len();
        let healed = heal_periodic_seams(&mut k, &mut combined).unwrap();
        assert_eq!(healed.refused_faces.len(), 1);
        assert_eq!(healed.healed_faces.len(), 1);
        let refused_face = healed.refused_faces[0].0;
        assert_eq!(
            problem_dirs(&k, &combined, refused_face),
            Some(SurfParamType::Both)
        );
        assert!(healed
            .created_faces
            .iter()
            .all(|&(_, parent)| parent != refused_face));
        assert_eq!(
            combined.face_list().len(),
            faces_before + healed.created_faces.len()
        );
    }

    #[test]
    fn gaps_in_period_handles_large_wrapped_spans_and_overflow_safely() {
        assert_eq!(gaps_in_period(&[[2.0, 8.0]], 0.0, 10.0), [(4.0, 0.0)]);

        let a = 1.3e308;
        let b = 1.65e308;
        let wrapped = [[1.25e308, 1.5e308], [1.3e308, 1.31e308]];
        assert!(gaps_in_period(&wrapped, a, b).is_empty());

        let oa = 1.0e308;
        let ob = oa + 1.0e300;
        let unrepresentable = [[-1.0e308, -1.0e308], [oa + 1.0e299, oa + 2.0e299]];
        assert!(gaps_in_period(&unrepresentable, oa, ob).is_empty());

        let with_nan = [[f64::NAN, 1.0], [1.0, 2.0], [5.0, 6.0]];
        let gaps = gaps_in_period(&with_nan, 0.0, 10.0);
        assert!(!gaps.is_empty());
        assert!(gaps.iter().all(|(w, m)| w.is_finite() && m.is_finite()));
        assert!(gaps.windows(2).all(|w| w[0].0 >= w[1].0));
    }

    #[test]
    fn gaps_in_period_preserves_main_order_for_equal_gaps() {
        let spans = [
            [0.0, 0.5235987755982988],
            [std::f64::consts::FRAC_PI_2, 2.0943951023931953],
            [PI, 3.6651914291880923],
            [4.71238898038469, 5.235987755982988],
        ];
        let gaps = gaps_in_period(&spans, -PI, PI);
        assert_eq!(gaps[0].1, -0.5235987755982991);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
