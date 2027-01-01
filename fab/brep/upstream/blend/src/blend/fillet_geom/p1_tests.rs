
    use super::*;
    use crate::nurbs::math::NOW;
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::topology::{Edgeuse, Vertexuse};

    fn bilinear_patch() -> Surface {
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 2.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(3.0, 0.0, 0.0, NOW),
                CPoint::new(3.0, 2.0, 0.5, NOW),
            ],
        ];
        let nurb = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    fn trim_test_curve(end: f64) -> BSplineCurve {
        let mut curve = BSplineCurve::create_line_segment(
            3,
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
        )
        .unwrap();
        curve
            .edit_parameterization(&Extent1d::from_min_max(0.0, end))
            .unwrap();
        curve
    }

    fn trim_test_geom() -> (FilletBrep, FilletGeomId, [EdgeId; 4]) {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        let start = fb
            .brep_mut()
            .add_vertex(Point3::new(0.0, 0.0, 0.0))
            .unwrap();
        let end = fb
            .brep_mut()
            .add_vertex(Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        let rails = std::array::from_fn(|_| {
            let edge = fb.new_fillet_edge(start, end, None).unwrap();
            let record = fb.brep_mut().edge_mut(edge).unwrap();
            record.curve = Some(Curve::from(trim_test_curve(1.0)));
            record.interval = Extent1d::from_min_max(0.0, 1.0);
            edge
        });
        let mut geom = FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap();
        geom.rails = [Some(rails[0]), Some(rails[1])];
        geom.other_rails1.push(rails[2]);
        geom.other_rails2.push(rails[3]);
        let g = fb.add_geom(geom);
        (fb, g, rails)
    }

    #[test]
    fn trim_geom_propagates_each_rail_curve_error_and_stops() {
        let k = Kernel::default();
        for failed in 0..4 {
            let (mut fb, g, rails) = trim_test_geom();
            fb.brep_mut().edge_mut(rails[failed]).unwrap().curve =
                Some(Curve::from(trim_test_curve(0.5)));
            let mut interval = Extent1d::from_min_max(0.25, 0.75);
            let mut failing_curve = trim_test_curve(0.5);
            let expected = failing_curve
                .trim(&k, &mut interval, TrimMode::Notify)
                .unwrap_err();
            assert_eq!(fb.trim_geom(&k, g, &mut interval).unwrap_err(), expected);
            for (i, rail) in rails.iter().enumerate() {
                let expected_interval = if i < failed {
                    interval
                } else {
                    Extent1d::from_min_max(0.0, 1.0)
                };
                assert_eq!(fb.brep().edge(*rail).unwrap().interval, expected_interval);
            }
        }
    }

    #[test]
    fn trim_geom_does_not_install_failed_rail_intersection() {
        let k = Kernel::default();
        let (mut fb, g, rails) = trim_test_geom();
        let old = Extent1d::from_min_max(2.0, 3.0);
        fb.brep_mut().edge_mut(rails[0]).unwrap().interval = old;
        let mut interval = Extent1d::from_min_max(0.25, 0.75);
        let expected = old.intersect(&interval).unwrap_err();
        assert_eq!(fb.trim_geom(&k, g, &mut interval).unwrap_err(), expected);
        assert_eq!(fb.brep().edge(rails[0]).unwrap().interval, old);
        // Successful curve edits before the failure remain, but later rails are untouched.
        assert_eq!(
            fb.brep()
                .edge(rails[0])
                .unwrap()
                .curve
                .as_ref()
                .unwrap()
                .natural_interval(),
            interval
        );
        assert_eq!(
            fb.brep().edge(rails[1]).unwrap().interval,
            Extent1d::from_min_max(0.0, 1.0)
        );
    }

    #[test]
    fn trim_geom_propagates_center_line_error_before_surface_edit() {
        let k = Kernel::default();
        let (mut fb, g, _) = trim_test_geom();
        let geom = fb.geom_mut(g).unwrap();
        geom.center_line_curve = Some(Curve::from(trim_test_curve(0.5)));
        geom.set_fillet_surface(Some(bilinear_patch()));
        let mut interval = Extent1d::from_min_max(0.25, 0.75);
        let expected = trim_test_curve(0.5)
            .trim(&k, &mut interval, TrimMode::Notify)
            .unwrap_err();
        assert_eq!(fb.trim_geom(&k, g, &mut interval).unwrap_err(), expected);
        assert_eq!(
            fb.geom(g)
                .unwrap()
                .fillet_surface(None)
                .unwrap()
                .unwrap()
                .natural_uv_domain_if_built()
                .u_interval(),
            Extent1d::from_min_max(0.0, 1.0)
        );
    }

    #[test]
    fn trim_geom_rejects_disjoint_surface_domain() {
        let k = Kernel::default();
        let (mut fb, g, rails) = trim_test_geom();
        for rail in rails {
            fb.brep_mut().edge_mut(rail).unwrap().curve = None;
        }
        fb.geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(bilinear_patch()));
        let mut interval = Extent1d::from_min_max(2.0, 3.0);
        let expected = Extent1d::from_min_max(0.0, 1.0)
            .intersect(&interval)
            .unwrap_err();
        assert_eq!(fb.trim_geom(&k, g, &mut interval).unwrap_err(), expected);
        assert_eq!(
            fb.geom(g)
                .unwrap()
                .fillet_surface(None)
                .unwrap()
                .unwrap()
                .natural_uv_domain_if_built()
                .u_interval(),
            Extent1d::from_min_max(0.0, 1.0)
        );
    }

    #[test]
    fn trim_geom_propagates_surface_trim_failure() {
        let k = Kernel::default();
        let (mut fb, g, rails) = trim_test_geom();
        for rail in rails {
            fb.brep_mut().edge_mut(rail).unwrap().curve = None;
        }
        let mut surface = bilinear_patch();
        fb.geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(bilinear_patch()));
        let mut interval = Extent1d::from_min_max(0.5, 0.5);
        let mut domain = surface.natural_uv_domain_if_built();
        domain.set_u_interval(&interval);
        let expected = surface.trim_with_domain(&k, &mut domain).unwrap_err();
        assert_eq!(fb.trim_geom(&k, g, &mut interval).unwrap_err(), expected);
    }

    #[test]
    fn crossed_surface_rejects_disjoint_rails() {
        let k = Kernel::default();
        let (mut fb, g, rails) = trim_test_geom();
        fb.geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(bilinear_patch()));
        let left = Extent1d::from_min_max(0., 0.4);
        let right = Extent1d::from_min_max(0.6, 1.);
        for (rail, span) in rails.into_iter().zip([left, right]) {
            let mut curve = trim_test_curve(1.);
            curve.edit_parameterization(&span).unwrap();
            let edge = fb.brep_mut().edge_mut(rail).unwrap();
            edge.interval = span;
            edge.curve = Some(Curve::from(curve));
        }
        assert_eq!(
            fb.trim_crossed_surface(&k, g).unwrap_err(),
            left.intersect(&right).unwrap_err()
        );
    }

    /// Two individually trimmed rails on the bilinear patch. Only the longer
    /// rail has an interior knot within snapping distance of the shorter end.
    #[test]
    fn crossed_surface_preserves_both_rail_ends_when_only_one_can_snap() {
        let k = Kernel::default();
        let short = 0.5 + 1e-11;
        let long = 0.5 + 1e-5;
        for reverse in [false, true] {
            let mut fb = FilletBrep::new();
            let mut geom = FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap();
            geom.set_fillet_surface(Some(bilinear_patch()));
            let mut ends = Vec::new();
            for (i, (v, end)) in [(0., long), (1., short)].into_iter().enumerate() {
                let point = |u| Point3::new(3. * u, 2. * v, 0.5 * u * v);
                let start = fb.brep_mut().add_vertex(point(0.)).unwrap();
                let finish = fb.brep_mut().add_vertex(point(end)).unwrap();
                let rail = fb.new_fillet_edge(start, finish, None).unwrap();
                let mut knots = vec![0., 0.];
                if i == 0 {
                    knots.push(0.5);
                }
                knots.extend([end, end]);
                let points = knots[1..knots.len() - 1]
                    .iter()
                    .map(|&u| {
                        let p = point(u);
                        CPoint::new(p.x, p.y, p.z, NOW)
                    })
                    .collect();
                let n = crate::nurbs::crv_basic::Curve::new(points, 1, knots).unwrap();
                let curve = Curve::from(BSplineCurve::from_nurb(n, 3, false));
                let edge = fb.brep_mut().edge_mut(rail).unwrap();
                edge.interval = curve.natural_interval();
                edge.curve = Some(curve);
                geom.rails[i] = Some(rail);
                ends.push((rail, end, point(end)));
            }
            if reverse {
                geom.rails.reverse();
            }
            let g = fb.add_geom(geom);
            fb.trim_crossed_surface(&k, g).unwrap();
            for (rail, end, vertex) in ends {
                let edge = fb.brep().edge(rail).unwrap();
                let curve = edge.curve.as_ref().unwrap();
                assert_eq!(curve.natural_interval().max(), end, "reverse {reverse}");
                assert_eq!(edge.interval.max(), end);
                assert!(curve.evaluate_point(&k, end).unwrap().distance(vertex) < 1e-12);
            }
            let surface = fb.geom(g).unwrap().fillet_surface(None).unwrap().unwrap();
            assert_eq!(
                surface.natural_uv_domain_if_built().u_interval().max(),
                long
            );
        }
    }

    #[test]
    fn trim_geom_keeps_successful_snapping_and_trims_all_geometry() {
        let k = Kernel::default();
        let (mut fb, g, rails) = trim_test_geom();
        fb.geom_mut(g).unwrap().center_line_curve = Some(Curve::from(trim_test_curve(1.0)));
        fb.geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(bilinear_patch()));
        let mut interval = Extent1d::from_min_max(-1e-14, 0.75);
        fb.trim_geom(&k, g, &mut interval).unwrap();
        assert_eq!(interval, Extent1d::from_min_max(0.0, 0.75));
        for rail in rails {
            let edge = fb.brep().edge(rail).unwrap();
            assert_eq!(edge.interval, interval);
            assert_eq!(edge.curve.as_ref().unwrap().natural_interval(), interval);
        }
        let geom = fb.geom(g).unwrap();
        assert_eq!(
            geom.center_line_curve.as_ref().unwrap().natural_interval(),
            interval
        );
        assert_eq!(
            geom.fillet_surface(None)
                .unwrap()
                .unwrap()
                .natural_uv_domain_if_built()
                .u_interval(),
            interval
        );
    }

    /// gen1440 (`blend.fillet_geom_p1`): `SmBSplineCurve::Trim` maps
    /// `SmTol::GetZoneTol3d(this)`, the rail edge's tolerance (zero on a fillet B-rep's
    /// rails), to find degenerate end spans. A tiny rail whose short last span is far
    /// below the system zone tolerance keeps its interior knot, as in C++; with the
    /// system tolerance the span was removed (3 control points instead of 4).
    #[test]
    fn trim_geom_maps_the_rail_edges_tolerance() {
        let k = Kernel::default();
        let (mut fb, g, rails) = trim_test_geom();
        let tiny = || {
            let nurb = crate::nurbs::crv_basic::Curve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(1e-9, 1e-9, 0.0, NOW),
                    CPoint::new(2e-9, 0.0, 0.0, NOW),
                    CPoint::new(3e-9, 1e-9, 0.0, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            )
            .unwrap();
            Curve::from(BSplineCurve::from_nurb(nurb, 3, false))
        };
        for rail in rails {
            assert_eq!(edge_unit::tolerance(fb.brep(), rail).unwrap(), 0.0);
            fb.brep_mut().edge_mut(rail).unwrap().curve = Some(tiny());
        }
        let mut interval = Extent1d::from_min_max(0.1, 0.55);
        fb.trim_geom(&k, g, &mut interval).unwrap();
        assert_eq!(interval, Extent1d::from_min_max(0.1, 0.55));
        for rail in rails {
            let curve = fb.brep().edge(rail).unwrap().curve.as_ref().unwrap();
            assert_eq!(curve.natural_interval(), interval);
            let crate::curve::curve::CurveKind::BSpline(b) = curve.kind() else {
                panic!("a B-spline rail");
            };
            assert_eq!(
                b.knots(None).unwrap(),
                (vec![0.1, 0.5, 0.55], vec![3, 1, 3])
            );
        }
    }

    #[test]
    fn noise_cleanup_rounds_near_decimals() {
        assert_eq!(clean_up_noise(1.0 + 1e-13), 1.0);
        assert_eq!(clean_up_noise(2.0 - 1e-13), 2.0);
        // the digits are re-assembled as 1 + 0.1 + 0.01 * 3 (as upstream)
        assert!((clean_up_noise(1.13 + 1e-13) - 1.13).abs() < 1e-15);
        assert_eq!(clean_up_noise(0.5 + 1e-14), 0.5);
        assert_eq!(clean_up_noise(0.123456789), 0.123456789);
        assert_eq!(clean_up_noise(-0.5), -0.5);
        let uv = cleanup_noise(Point2::new(1.0 + 1e-13, 2.5));
        assert_eq!(uv, Point2::new(1.0, 2.5));
    }

    #[test]
    fn seam_checks_move_points_by_a_period() {
        let s = bilinear_patch();
        let mut uv = Point2::new(1.2, 0.5);
        assert!(check_seam_out(&s, &mut uv, 1e-9, SurfParamType::U));
        assert_eq!(uv, Point2::new(1.2 - 1.0, 0.5));
        let mut uv = Point2::new(0.5, 0.5);
        assert!(!check_seam_out(&s, &mut uv, 1e-9, SurfParamType::Both));
        assert!(!check_seam_out(&s, &mut uv, 1e-9, SurfParamType::Neither));
        let mut unset = Point2::new(-BIG_DOUBLE, 0.5);
        assert!(!check_seam_out(&s, &mut unset, 1e-9, SurfParamType::U));

        let mut uv = Point2::new(0.0, 0.3);
        assert!(check_seam_on(&s, &mut uv, 1e-9, SurfParamType::U));
        assert_eq!(uv, Point2::new(1.0, 0.3));
        let mut uv = Point2::new(0.3, 1.0);
        assert!(check_seam_on(&s, &mut uv, 1e-9, SurfParamType::V));
        assert_eq!(uv, Point2::new(0.3, 0.0));
        assert!(!check_seam_on(&s, &mut uv, 1e-9, SurfParamType::Neither));
    }

    /// A flat bilinear patch over [0,3] x [0,2] at height `z`.
    fn flat_patch(z: f64) -> Surface {
        let net = vec![
            vec![CPoint::new(0.0, 0.0, z, NOW), CPoint::new(0.0, 2.0, z, NOW)],
            vec![CPoint::new(3.0, 0.0, z, NOW), CPoint::new(3.0, 2.0, z, NOW)],
        ];
        let nurb = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// #19827 (TE-B-F1): a point that no tolerance drops onto the surface is an answer,
    /// `None`, not an error (upstream's `SM_ERR` "Unable to drop point"); a point on the
    /// surface drops.
    #[test]
    fn a_point_off_the_surface_drops_to_none() {
        let k = &Kernel::default();
        let s = bilinear_patch();
        let miss = surface_drop_point(
            k,
            &s,
            Some(SurfaceHandle::Surface(&s)),
            Point3::new(1.0, 1.0, 5.0),
            1e-3,
        )
        .unwrap();
        assert!(miss.is_none());
        let hit = surface_drop_point(
            k,
            &s,
            Some(SurfaceHandle::Surface(&s)),
            Point3::new(0.0, 0.0, 0.0),
            1e-3,
        )
        .unwrap()
        .unwrap();
        assert!(!hit.is_empty());
    }

    #[test]
    fn surface_drop_point_accepts_face_owned_surface() {
        use solidcore_kernel::geom::assert_array::labels::FACE_TYPE;
        use solidcore_kernel::geom::attribute::ObjectKey;
        use solidcore_kernel::geom::object::ObjectRef;

        let mut s = bilinear_patch();
        s.set_owner(Some(ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(1),
        }));
        s.set_owner_zone_tol_3d(Some(1e-5));

        let mut plane = Surface::from(solidcore_kernel::surface::plane::Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        ));
        plane.set_owner(Some(ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(2),
        }));
        plane.set_owner_zone_tol_3d(Some(1e-5));

        for doing_boolean in [false, true] {
            let mut k = Kernel::default();
            k.context.set_doing_boolean(doing_boolean);
            for surf in [&s, &plane] {
                let hit = surface_drop_point(
                    &k,
                    surf,
                    Some(SurfaceHandle::Surface(surf)),
                    Point3::new(0.0, 0.0, 0.0),
                    1e-3,
                )
                .expect("untrimmed surface_drop_point must not require SmFace")
                .expect("point lies on surface");
                assert!(!hit.is_empty());
            }
        }
    }

    /// #19827 (TE-B-F1): a start point that drops onto one surface but not the other gives
    /// no curve (`None`), before the direction is unitised, as upstream returns the drop's
    /// status before `Unitize`.
    #[test]
    fn two_points_off_a_surface_give_no_curve_and_keep_the_direction() {
        let k = &Kernel::default();
        let s1 = flat_patch(0.0);
        let s2 = flat_patch(10.0);
        // off both surfaces: the first drop misses
        let mut dir = Vec3::new(0.0, 2.0, 0.0);
        let r = two_pnts_intersection(
            k,
            Point3::new(1.0, 1.0, 5.0),
            None,
            &mut dir,
            None,
            &s1,
            &s2,
            1e-6,
        )
        .unwrap();
        assert!(r.is_none());
        assert_eq!(dir, Vec3::new(0.0, 2.0, 0.0));
        // on the first surface only: the second drop misses
        let r = two_pnts_intersection(
            k,
            Point3::new(1.0, 1.0, 0.0),
            None,
            &mut dir,
            None,
            &s1,
            &s2,
            1e-6,
        )
        .unwrap();
        assert!(r.is_none());
        assert_eq!(dir, Vec3::new(0.0, 2.0, 0.0));
        // a start on both and an end off both: the end drop onto the first surface misses
        let r = two_pnts_intersection(
            k,
            Point3::new(1.0, 1.0, 0.0),
            Some(Point3::new(2.0, 1.0, 3.0)),
            &mut dir,
            None,
            &s1,
            &s1,
            1e-6,
        )
        .unwrap();
        assert!(r.is_none());
        assert_eq!(dir, Vec3::new(0.0, 2.0, 0.0));
        // the plane x = 1 over y in [0,2], z in [-1,1]: the start (1,1,0) is on both
        // surfaces, the end (2,1,0) on the first only, so the end drop onto the second misses
        let net = vec![
            vec![
                CPoint::new(1.0, 0.0, -1.0, NOW),
                CPoint::new(1.0, 0.0, 1.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 2.0, -1.0, NOW),
                CPoint::new(1.0, 2.0, 1.0, NOW),
            ],
        ];
        let wall = Surface::from(BSplineSurface::from_nurb(
            NurbSurface::new(
                net,
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        ));
        let r = two_pnts_intersection(
            k,
            Point3::new(1.0, 1.0, 0.0),
            Some(Point3::new(2.0, 1.0, 0.0)),
            &mut dir,
            None,
            &s1,
            &wall,
            1e-6,
        )
        .unwrap();
        assert!(r.is_none());
        assert_eq!(dir, Vec3::new(0.0, 2.0, 0.0));
    }

    #[test]
    fn surface_closure_of_an_open_patch_is_neither() {
        let k = &Kernel::default();
        let s = bilinear_patch();
        let closure = set_surface_closure(k, &s, &s.natural_uv_domain_if_built()).unwrap();
        assert_eq!(closure, SurfParamType::Neither);
    }

    #[test]
    fn order_check_uses_chord_and_tangent() {
        let mut a = TsectPnt::new();
        *a.crv_pos_mut() = Point3::new(0.0, 0.0, 0.0);
        *a.crv_deriv_mut() = Vec3::new(1.0, 0.0, 0.0);
        let mut b = TsectPnt::new();
        *b.crv_pos_mut() = Point3::new(2.0, 0.0, 0.0);
        *b.crv_deriv_mut() = Vec3::new(1.0, 0.0, 0.0);
        let pts = vec![a, b];
        assert!(is_order_correct(&pts, 0, 1).unwrap());
        assert!(!is_order_correct(&pts, 1, 0).unwrap());
        assert!(is_order_correct(&pts, 0, 2).is_err());
    }

    #[test]
    fn interpolation_picks_line_conic_and_hermite() {
        // colinear: a line
        let mut sv = Vec3::new(1.0, 0.0, 0.0);
        let mut ev = Vec3::new(1.0, 0.0, 0.0);
        let c = interpolate_endpts_and_tangents(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            &mut sv,
            &mut ev,
            3,
        )
        .unwrap();
        assert_eq!(c.degree().unwrap(), 1);

        // tangents meeting between the points at 90 degrees: a circular arc
        let mut sv = Vec3::new(1.0, 0.0, 0.0);
        let mut ev = Vec3::new(0.0, 1.0, 0.0);
        let c = interpolate_endpts_and_tangents(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
            &mut sv,
            &mut ev,
            3,
        )
        .unwrap();
        assert_eq!(c.degree().unwrap(), 2);
        let mid = c.evaluate_point(0.5).unwrap();
        let r = (mid - Point3::new(0.0, 1.0, 0.0)).length();
        assert!((r - 1.0).abs() < 1e-12);

        // tangent lines meeting behind the start point: a cubic Hermite
        let mut sv = Vec3::new(0.0, 1.0, 0.0);
        let mut ev = Vec3::new(1.0, 1.0, 0.0);
        let c = interpolate_endpts_and_tangents(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            &mut sv,
            &mut ev,
            2,
        )
        .unwrap();
        assert_eq!(c.degree().unwrap(), 3);
        assert_eq!(c.dim(), 2);
    }

    /// The corner curve at the tip of a rib 1 mm rounds run up to (#29150), in the
    /// parameter space of the wall the rib stands on: from `s` on the upright round's
    /// contact line to `e` on the level one's, round their crossing `x`. The tangents
    /// are the first derivatives of the rails' interpolant there, as the caller has
    /// them: 11.7 and 4 long.
    fn rib_tip_corner_curve_data() -> (Point3, Vec3, Point3, Vec3, Point3) {
        let s = Point3::new(11.0, 16.323_825_022_320_094, 0.0);
        let e = Point3::new(13.0, 22.176_174_977_679_9, 0.0);
        let x = Point3::new(11.0, 22.176_174_977_679_9, 0.0);
        let ts = Vec3::new(0.0, 11.704_699_910_719_611, 0.0);
        let te = Vec3::new(-4.0, 0.0, 0.0);
        (s, ts, e, te, x)
    }

    /// The curve is the same whichever rail it starts from: the mirror image of a
    /// corner has the mirror image of its curve (#29150, where one side of a rib got a
    /// curve that shot 14.7 mm past the crossing and the other side one that did not).
    #[test]
    fn cubic_rail_rail_curve_is_the_same_from_either_end() {
        let (s, ts, e, te, x) = rib_tip_corner_curve_data();
        let forward = cubic_rail_rail_curve(s, ts, e, te, x, 0.3).unwrap();
        let backward = cubic_rail_rail_curve(e, te, s, ts, x, 0.3).unwrap();
        for i in 0..=16 {
            let t = f64::from(i) / 16.0;
            let a = forward.evaluate_point(t).unwrap();
            let b = backward.evaluate_point(1.0 - t).unwrap();
            assert!(a.distance(b) < 1e-12, "at {t}: {a:?} and {b:?}");
        }
    }

    /// The curve is a cubic whose handles lie on the rails, `bulge_factor` of the way
    /// from each end to the crossing, however long the tangents passed in are: it
    /// stays in the triangle of its ends and the crossing, and leaves along the rails.
    #[test]
    fn cubic_rail_rail_curve_stays_between_its_ends_and_the_crossing() {
        let (s, ts, e, te, x) = rib_tip_corner_curve_data();
        let c = cubic_rail_rail_curve(s, ts, e, te, x, 0.3).unwrap();
        assert_eq!(c.degree().unwrap(), 3);
        assert_eq!(c.dim(), 2);
        let handles: Vec<Point3> = c
            .control_points()
            .unwrap()
            .iter()
            .map(|p| Point3::new(p.x, p.y, 0.0))
            .collect();
        let expected = [s, s + (x - s) * 0.3, x, e + (x - e) * 0.3, e];
        assert_eq!(handles.len(), expected.len());
        for (h, want) in handles.iter().zip(expected) {
            assert!(h.distance(want) < 1e-12, "{h:?} for {want:?}");
        }
        // inside the triangle s, x, e: right of the upright rail, below the level one,
        // and on the crossing's side of the chord
        let chord = e - s;
        for i in 0..=64 {
            let p = c.evaluate_point(f64::from(i) / 64.0).unwrap();
            assert!(
                p.x >= s.x - 1e-12 && p.y <= e.y + 1e-12,
                "{p:?} is past a rail"
            );
            let side = chord.x * (p.y - s.y) - chord.y * (p.x - s.x);
            assert!(side >= -1e-12, "{p:?} is on the far side of the chord");
        }
        // the same curve for unit tangents
        let unit = cubic_rail_rail_curve(
            s,
            Vec3::new(0.0, 1.0, 0.0),
            e,
            Vec3::new(-1.0, 0.0, 0.0),
            x,
            0.3,
        )
        .unwrap();
        for i in 0..=16 {
            let t = f64::from(i) / 16.0;
            let a = c.evaluate_point(t).unwrap();
            let b = unit.evaluate_point(t).unwrap();
            assert!(a.distance(b) < 1e-12, "at {t}: {a:?} and {b:?}");
        }
    }

    #[test]
    fn capping_fills_the_gap_with_iso_lines() {
        let k = Kernel::default();
        let s = bilinear_patch();
        let c1 = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(0.2, 0.2, 0.0),
                Point3::new(0.6, 0.3, 0.0),
            )
            .unwrap(),
        );
        let c2 = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(0.7, 0.9, 0.0),
                Point3::new(0.8, 0.8, 0.0),
            )
            .unwrap(),
        );
        let mut c3 = Vec::new();
        let mut uv = Vec::new();
        let mut or = Vec::new();
        // the cap lines are iso-parametric and lifted through sm_ExtractIsoCurve
        join_verts_by_capping(
            &k,
            1e-6,
            &s,
            &c1,
            OrientType::Same,
            &c2,
            OrientType::Same,
            &mut c3,
            &mut uv,
            &mut or,
        )
        .unwrap();
        assert_eq!(uv.len(), 3);
        assert_eq!(c3.len(), 3);
        assert_eq!(or, vec![OrientType::Same; 3]);
    }

    #[test]
    fn pseudo_brep_records_and_destructors() {
        let k = Kernel::default();
        let mut fb = FilletBrep::new();
        assert!(fb.editing_enabled());
        let v0 = fb
            .brep_mut()
            .add_vertex(Point3::new(0.0, 0.0, 0.0))
            .unwrap();
        let v1 = fb
            .brep_mut()
            .add_vertex(Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        fb.insert_fillet_vertex(v0, FilletVertex::new(&k, None));
        fb.insert_fillet_vertex(v1, FilletVertex::new(&k, Some(FilletCornerId(3))));
        let e = fb.new_fillet_edge(v0, v1, None).unwrap();
        assert_eq!(fb.edge_list(), &[e]);
        fb.fillet_edge_mut(e)
            .unwrap()
            .set_fillet_edge_type(FilletEdgeType::Rail);
        assert_eq!(fb.fillet_edge(e).unwrap().name(), Some("SM_FE_RAIL"));

        // two edge uses with their vertex uses, as MakeFilletEdge builds them
        let eu1 = fb
            .brep_mut()
            .add_edgeuse_record(Edgeuse::default())
            .unwrap();
        let eu2 = fb
            .brep_mut()
            .add_edgeuse_record(Edgeuse::default())
            .unwrap();
        let vu1 = fb
            .brep_mut()
            .add_vertexuse_record(Vertexuse::default())
            .unwrap();
        let vu2 = fb
            .brep_mut()
            .add_vertexuse_record(Vertexuse::default())
            .unwrap();
        for (eu, vu, v, o) in [
            (eu1, vu1, v0, OrientType::Same),
            (eu2, vu2, v1, OrientType::Opposite),
        ] {
            let b = fb.brep_mut();
            b.edgeuse_mut(eu).unwrap().edge = Some(e);
            b.edgeuse_mut(eu).unwrap().orientation = o;
            b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
            b.vertexuse_mut(vu).unwrap().vertex = Some(v);
            b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(eu));
            b.vertex_mut(v).unwrap().vertexuses.push(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
            fb.insert_fillet_edgeuse(eu, FilletEdgeuse::default());
            fb.insert_fillet_vertexuse(vu, FilletVertexuse::new());
        }
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        fb.geom_mut(g).unwrap().set_rail(0, Some(e));
        fb.set_edgeuse_fillet_geom(eu1, Some(g)).unwrap();
        assert_eq!(fb.geom(g).unwrap().ref_eus, vec![eu1]);
        assert_eq!(fb.vertex_fillet_geoms(v0).unwrap(), vec![g]);
        assert_eq!(
            fb.vertex_fillet_geoms(v1).unwrap(),
            Vec::<FilletGeomId>::new()
        );
        assert_eq!(
            fb.vu_at_rail_end(v0, Some(g), None, None).unwrap(),
            Some(vu1)
        );
        assert_eq!(fb.vu_at_rail_end(v0, None, Some(vu1), None).unwrap(), None);
        assert_eq!(fb.rail_vertexuse(g, 0, 0).unwrap(), Some(vu1));
        assert_eq!(fb.rail_vertexuse(g, 0, 1).unwrap(), Some(vu2));
        assert!(fb.rail_vertexuse(g, 1, 0).is_err());

        // mates
        fb.fillet_vertex_mut(v0).unwrap().set_mate(1, Some(v1));
        fb.fillet_vertex_mut(v1).unwrap().set_mate(0, Some(v0));
        fb.delete_fillet_vertex(v0).unwrap();
        assert!(fb.fillet_vertex(v0).is_err());
        assert_eq!(fb.fillet_vertex(v1).unwrap().mate(0), None);
        assert!(fb.brep().vertex(v0).unwrap().vertexuses.is_empty());

        // a use re-pointed to another geometry stays listed by the first (AddUnique only),
        // and a side use is listed by its geometry: the deleted uses leave every list
        let g2 = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        fb.set_edgeuse_fillet_geom(eu1, Some(g2)).unwrap();
        fb.geom_mut(g2).unwrap().add_side_fillet_edgeuse(eu2);
        assert_eq!(fb.geom(g).unwrap().ref_eus, vec![eu1]);
        assert_eq!(fb.geom(g2).unwrap().ref_eus, vec![eu1]);

        fb.delete_fillet_edge(e).unwrap();
        assert!(fb.edge_list().is_empty());
        assert!(fb.fillet_edge(e).is_err());
        assert!(fb.brep().vertex(v1).unwrap().vertexuses.is_empty());
        for geom in [g, g2] {
            assert!(fb.geom(geom).unwrap().ref_eus.is_empty(), "{geom:?}");
            assert!(fb.geom(geom).unwrap().side_eus.is_empty(), "{geom:?}");
        }
        // SmFilletBrep() made the infinite region: the edge use is owned by its first
        // shell (an artifact shell vertex when the region had none)
        let eu = fb.new_fillet_edgeuse().unwrap();
        let reg = fb.brep().infinite_region().unwrap();
        let shell = *fb
            .brep()
            .region(reg)
            .unwrap()
            .get_shells(None, |_, _| Ok(false))
            .unwrap()
            .first()
            .unwrap();
        assert_eq!(
            fb.brep().edgeuse(eu).unwrap().owner,
            EdgeuseOwner::Shell(Some(shell))
        );
    }

    /// `delete_wire_fillet_edge` (an End's wire edge, `SmBrep::DeleteEdge`): its edge uses
    /// leave the lists of every geometry that named them, as `delete_fillet_edge`'s do; a
    /// geometry split later reads its referenced uses' records (`TopologySplit`).
    #[test]
    fn a_deleted_wire_edge_s_uses_leave_every_geometry() {
        let mut k = Kernel::default();
        let mut fb = FilletBrep::new();
        let v0 = fb
            .brep_mut()
            .add_vertex(Point3::new(0.0, 0.0, 0.0))
            .unwrap();
        let v1 = fb
            .brep_mut()
            .add_vertex(Point3::new(1.0, 0.0, 0.0))
            .unwrap();
        fb.insert_fillet_vertex(v0, FilletVertex::new(&k, None));
        fb.insert_fillet_vertex(v1, FilletVertex::new(&k, None));
        let e = fb.make_fillet_edge(Some(v0), Some(v1), None).unwrap();
        let prim = primary_edgeuse(fb.brep(), e).unwrap().unwrap();
        let mate_eu = mate(fb.brep(), prim).unwrap().unwrap();
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        let g2 = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap());
        fb.set_edgeuse_fillet_geom(prim, Some(g)).unwrap();
        fb.set_edgeuse_fillet_geom(prim, Some(g2)).unwrap();
        fb.geom_mut(g2).unwrap().add_side_fillet_edgeuse(mate_eu);
        fb.delete_wire_fillet_edge(&mut k, e).unwrap();
        assert!(fb.fillet_edge(e).is_err());
        for geom in [g, g2] {
            assert!(fb.geom(geom).unwrap().ref_eus.is_empty(), "{geom:?}");
            assert!(fb.geom(geom).unwrap().side_eus.is_empty(), "{geom:?}");
        }
    }

    #[test]
    fn kind_of_chains_and_type_codes() {
        assert!(fillet_vertex_is_kind_of(FILLET_VERTEX_TYPE));
        assert!(fillet_vertex_is_kind_of(crate::topology::vertex::TYPE));
        assert!(fillet_vertex_is_kind_of(crate::topology::topology::TYPE));
        assert!(!fillet_vertex_is_kind_of(FILLET_EDGE_TYPE));
        assert!(fillet_edge_is_kind_of(edge_unit::TYPE));
        assert!(fillet_edgeuse_is_kind_of(eu1::TYPE));
        assert!(fillet_vertexuse_is_kind_of(
            crate::topology::vertexuse::TYPE
        ));
        assert!(!fillet_vertexuse_is_kind_of(FILLET_BREP_TYPE));
        assert_eq!(FilStatus::from_code(7), Some(FilStatus::NoIntRailEu));
        assert_eq!(FilletEdgeType::from_code(99), None);
    }
    /// A cubic-by-linear B-spline strip: rows `i = 0..4` at `x = x0 + i`, columns at
    /// `y = 0` and `y = 2`, `z = 0`.
    fn cubic_strip(x0: f64) -> Surface {
        let net = (0..4)
            .map(|i| {
                let x = x0 + f64::from(i);
                vec![CPoint::new(x, 0.0, 0.0, NOW), CPoint::new(x, 2.0, 0.0, NOW)]
            })
            .collect();
        let nurb = NurbSurface::new(
            net,
            3,
            1,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// Two fillet geometries at an Nx2 corner: geometry 0's strip starts at `x = 0.5`
    /// (its rails are two edges with one edge use and vertex use each), geometry 1's
    /// ends at `x = 3`, where the corner vertices sit. Returns the B-rep, the
    /// geometries, the corner vertices and the edge use / vertex use of rail 0.
    fn corner_for_examine(
        k: &Kernel,
    ) -> (
        FilletBrep,
        [FilletGeomId; 2],
        [VertexId; 2],
        EdgeuseId,
        VertexuseId,
    ) {
        let mut fb = FilletBrep::new();
        let add_v = |fb: &mut FilletBrep, p: Point3| {
            let v = fb.brep_mut().add_vertex(p).unwrap();
            fb.insert_fillet_vertex(v, FilletVertex::new(k, None));
            v
        };
        let start_fv = add_v(&mut fb, Point3::new(3.0, 0.0, 0.0));
        let end_fv = add_v(&mut fb, Point3::new(3.0, 2.0, 0.0));
        let mut rails = [None, None];
        let mut rail0_uses = None;
        for rail in &mut rails {
            let va = add_v(&mut fb, Point3::new(0.5, 0.0, 0.0));
            let vb = add_v(&mut fb, Point3::new(3.5, 0.0, 0.0));
            let e = fb.new_fillet_edge(va, vb, None).unwrap();
            let eu = fb
                .brep_mut()
                .add_edgeuse_record(Edgeuse::default())
                .unwrap();
            let vu = fb
                .brep_mut()
                .add_vertexuse_record(Vertexuse::default())
                .unwrap();
            let b = fb.brep_mut();
            b.edgeuse_mut(eu).unwrap().edge = Some(e);
            b.edgeuse_mut(eu).unwrap().vertexuse = Some(vu);
            b.vertexuse_mut(vu).unwrap().vertex = Some(va);
            b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(eu));
            b.vertex_mut(va).unwrap().vertexuses.push(vu);
            b.edge_mut(e).unwrap().edgeuses.push(eu);
            fb.insert_fillet_edgeuse(eu, FilletEdgeuse::default());
            fb.insert_fillet_vertexuse(vu, FilletVertexuse::new());
            *rail = Some(e);
            rail0_uses.get_or_insert((eu, vu));
        }
        let mut g0 = FilletGeom::new(k, None, FilletGeomType::Blends).unwrap();
        g0.set_fillet_surface(Some(cubic_strip(0.5)));
        g0.rails = rails;
        let mut g1 = FilletGeom::new(k, None, FilletGeomType::Blends).unwrap();
        g1.set_fillet_surface(Some(cubic_strip(0.0)));
        let g0 = fb.add_geom(g0);
        let g1 = fb.add_geom(g1);
        let (eu, vu) = rail0_uses.unwrap();
        (fb, [g0, g1], [start_fv, end_fv], eu, vu)
    }

    #[test]
    fn examine_copies_the_good_row_rebuilds_the_rail_and_drops_it() {
        use crate::blend::fillet_custom_solver::SurfaceId;
        let k = Kernel::default();
        let (mut fb, [g0, g1], [start_fv, end_fv], eu, vu) = corner_for_examine(&k);
        // stale cached state the rail's SetCurve notification must clear
        {
            let mut sv = Vec3::new(1.0, 0.0, 0.0);
            let mut ev = Vec3::new(1.0, 0.0, 0.0);
            let line = interpolate_endpts_and_tangents(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                &mut sv,
                &mut ev,
                2,
            )
            .unwrap();
            let b = fb.brep_mut();
            let rec = b.edgeuse_mut(eu).unwrap();
            rec.uv_trim_curve = Some(Curve::from(line));
            rec.max_edge_face_gap.edgeuse = Some(eu);
            rec.max_edge_face_gap.gap_3d = 0.25;
            let vrec = b.vertexuse_mut(vu).unwrap();
            vrec.vertex_edge_gap.vertexuse = Some(vu);
            vrec.vertex_face_gap.vertexuse = Some(vu);
        }
        let mut solver = ConstantRadiusAssistedFs::from_parts(
            1e-6,
            1e-3,
            1e-6,
            [0.25, 0.25],
            [
                Some(
                    OffsetSurface::new(&k, 0.25, cubic_strip(0.0), SurfaceId::Free(1), 0).unwrap(),
                ),
                None,
            ],
            [1.0, -1.0],
            [None, None],
        );
        let err = examine_n_fix_fillet_geoms(
            &k,
            &mut fb,
            g0,
            true,
            g1,
            false,
            start_fv,
            end_fv,
            1e-6,
            [Some(&mut solver), None],
        )
        .unwrap_err();
        // the real drop runs on rail 0 (a failed drop skips the rail); rail 1 has no
        // solver offset surface, which upstream dereferences without a check
        // #13790, #15034: a defect with the status of the bare `Upstream` it replaced
        assert_eq!(
            (err.operation(), err.blend_failure()),
            (
                OP_EXAMINE,
                Some(&BlendFailure::Defect {
                    why: SOLVER_NO_OFFSET_SURFACE
                })
            )
        );
        assert_eq!(err.upstream_status(), Some(1006));
        // the offset distance was zeroed for the drop and restored
        assert_eq!(
            solver.solver.surfaces[0]
                .as_ref()
                .unwrap()
                .surface
                .offset_distance(),
            0.25
        );
        // geometry 0's start row is now geometry 1's end row; its other rows are its own
        let near = |a: Point3, b: Point3| a.distance(b) < 1e-12;
        let s0 = fb.geom(g0).unwrap().fillet_surface(None).unwrap().unwrap();
        let at = |u: f64, v: f64| s0.evaluate_point(&k, Point2::new(u, v)).unwrap();
        assert!(near(at(0.0, 0.0), Point3::new(3.0, 0.0, 0.0)));
        assert!(near(at(0.0, 1.0), Point3::new(3.0, 2.0, 0.0)));
        assert!(near(at(1.0, 0.0), Point3::new(3.5, 0.0, 0.0)));
        // rail 0 is the v = 0 iso-curve of the adjusted surface; rail 1's iso-curve is
        // set before its drop hits the missing offset surface
        let rails = fb.geom(g0).unwrap().rails;
        let rail0 = fb.brep().edge(rails[0].unwrap()).unwrap();
        let curve = rail0.curve.as_ref().unwrap();
        let ivl = curve.natural_interval();
        assert!(near(
            curve.evaluate_point(&k, ivl.min()).unwrap(),
            Point3::new(3.0, 0.0, 0.0)
        ));
        assert!(near(
            curve.evaluate_point(&k, ivl.max()).unwrap(),
            Point3::new(3.5, 0.0, 0.0)
        ));
        assert!(fb.brep().edge(rails[1].unwrap()).unwrap().curve.is_some());
        // the SetCurve notification cleared the cached state of rail 0's uses
        let rec = fb.brep().edgeuse(eu).unwrap();
        assert!(rec.uv_trim_curve.is_none());
        assert!(rec.drop_curve_fail.is_none());
        assert!(!rec.max_edge_face_gap.is_init());
        let vrec = fb.brep().vertexuse(vu).unwrap();
        assert!(!vrec.vertex_edge_gap.is_init());
        assert!(!vrec.vertex_face_gap.is_init());

        // without the solver the same path is upstream's null dereference
        let (mut fb, [g0, g1], [start_fv, end_fv], _, _) = corner_for_examine(&k);
        let err = examine_n_fix_fillet_geoms(
            &k,
            &mut fb,
            g0,
            true,
            g1,
            false,
            start_fv,
            end_fv,
            1e-6,
            [None, None],
        )
        .unwrap_err();
        assert_eq!(
            (err.operation(), err.blend_failure()),
            (
                OP_EXAMINE,
                Some(&BlendFailure::FilletSetUpInvalid(
                    FilletSetUp::RailOffsetSurface
                ))
            )
        );
        assert_eq!(err.upstream_status(), Some(1006));
        assert_eq!(err.kind(), crate::error::ErrorKind::InvalidInput);
        // and with the good surface meeting the corner nothing is adjusted
        let (mut fb, [_, g1], [start_fv, end_fv], _, _) = corner_for_examine(&k);
        examine_n_fix_fillet_geoms(
            &k,
            &mut fb,
            g1,
            false,
            g1,
            false,
            start_fv,
            end_fv,
            1e-6,
            [None, None],
        )
        .unwrap();
    }

    #[test]
    fn transferred_fillet_surface_resolves_in_its_owning_body() {
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        let k = Kernel::default();
        let mut body = Brep::new_with_infinite_region().unwrap();
        let shell = ShellId::from_index(0);
        let face = body
            .add_face_record(crate::topology::Face {
                surface: Some(bilinear_patch()),
                ..crate::topology::Face::new(shell)
            })
            .unwrap();
        let identity = ObjectRef {
            type_code: 1,
            key: ObjectKey(7),
        };
        let mut g = FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap();
        g.set_fillet_surface(Some(bilinear_patch()));
        // Before MakeFaceBrep the geometry owns the surface; no body is needed.
        assert!(g.fillet_surface(None).unwrap().is_some());
        g.fillet_surface = Some(FilletSurfaceStorage::ManagedFace {
            body: identity,
            face,
        });
        let installed = g
            .fillet_surface(Some(FilletSurfaceOwner {
                identity,
                body: &body,
            }))
            .unwrap()
            .unwrap();
        assert!(core::ptr::eq(
            installed,
            body.face(face).unwrap().surface.as_ref().unwrap()
        ));
        for owner in [
            None,
            Some(FilletSurfaceOwner {
                identity: ObjectRef {
                    type_code: 1,
                    key: ObjectKey(8),
                },
                body: &body,
            }),
        ] {
            assert!(matches!(
                g.fillet_surface(owner),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        // Writes go to the face's surface.
        let flat = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        *g.fillet_surface_mut(Some(FilletSurfaceOwner {
            identity,
            body: &mut body,
        }))
        .unwrap()
        .unwrap() = flat;
        assert!(matches!(
            g.fillet_surface_mut(None),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            body.face(face).unwrap().surface.as_ref().unwrap().kind(),
            SurfaceKind::Plane(_)
        ));
        // A face without a surface is upstream's NULL. The caller removed it from its own
        // owner body, so it is the caller's input (#21321 review), at the face.
        body.face_mut(face).unwrap().surface = None;
        let removed = |e: &SolidError| {
            assert_eq!(
                (e.operation(), e.blend_failure(), e.upstream_status()),
                (
                    OP_FILLET_SURFACE,
                    Some(&BlendFailure::BoundSurfaceRemoved),
                    Some(SM_ERR_NULL_POINTER)
                ),
                "{e:?}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
            assert!(!e.is_defect(), "{e:?}");
            assert_eq!(e.entity(), Some(EntityRef::Face(face)), "{e:?}");
        };
        removed(
            &g.fillet_surface(Some(FilletSurfaceOwner {
                identity,
                body: &body,
            }))
            .unwrap_err(),
        );
        removed(
            &g.fillet_surface_mut(Some(FilletSurfaceOwner {
                identity,
                body: &mut body,
            }))
            .unwrap_err(),
        );
    }

    /// #21321 review: a geometry without its own offset surface reads its solver's, and
    /// `FilletGeom::new` takes no solver, so a missing `solver` is the caller's set-up
    /// (`RailOffsetSurface`, `SM_ERR_NULL_POINTER`), not a defect; an own offset surface
    /// needs no solver.
    #[test]
    fn offset_surface_without_its_solver_is_the_callers_set_up() {
        let k = Kernel::default();
        let mut g = FilletGeom::new(&k, None, FilletGeomType::Blends).unwrap();
        for rail in 0..2 {
            let e = g.offset_surface(rail, None).unwrap_err();
            assert_eq!(
                (e.operation(), e.blend_failure(), e.upstream_status()),
                (
                    OP_OFFSET,
                    Some(&BlendFailure::FilletSetUpInvalid(
                        FilletSetUp::RailOffsetSurface
                    )),
                    Some(SM_ERR_NULL_POINTER)
                ),
                "{e:?}"
            );
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput, "{e:?}");
            assert!(!e.is_defect(), "{e:?}");
        }
        let own = OffsetSurface::new(
            &k,
            0.5,
            bilinear_patch(),
            crate::blend::fillet_custom_solver::SurfaceId::Free(0),
            0,
        )
        .unwrap();
        g.set_offset_surface(0, Some(own)).unwrap();
        assert!(g.offset_surface(0, None).unwrap().is_some());
        assert!(g.offset_surface(1, None).is_err());
    }

    /// WR-612 (fork ceb3272): a fillet edge along the x axis from 0 to 10, split in two in
    /// the fillet B-rep. The first half lies on its curve exactly; the second half only to
    /// its tolerance (1e-8 off, a different evaluation of the same curve). Both halves are
    /// found; upstream keeps only the first. A near edge whose ends are off the curve (a different curve crossing near its
    /// midpoint) is never taken.
    #[test]
    fn wr_612_split_fillet_edge_keeps_its_near_half() {
        let line =
            |a: Point3, b: Point3| Curve::from(BSplineCurve::create_line_segment(3, a, b).unwrap());
        let found = |second: (Point3, Point3)| {
            let k = Kernel::default();
            let mut fb = FilletBrep::new();
            let start = fb
                .brep_mut()
                .add_vertex(Point3::new(0.0, 0.0, 0.0))
                .unwrap();
            let end = fb
                .brep_mut()
                .add_vertex(Point3::new(10.0, 0.0, 0.0))
                .unwrap();
            let e = fb.new_fillet_edge(start, end, None).unwrap();
            let record = fb.brep_mut().edge_mut(e).unwrap();
            record.curve = Some(line(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
            ));
            record.interval = Extent1d::from_min_max(0.0, 1.0);
            // the fillet B-rep: the two halves
            let mut body = FilletBrep::new();
            let mut half = |a: Point3, b: Point3| {
                let va = body.brep_mut().add_vertex(a).unwrap();
                let vb = body.brep_mut().add_vertex(b).unwrap();
                let h = body.new_fillet_edge(va, vb, None).unwrap();
                let r = body.brep_mut().edge_mut(h).unwrap();
                r.curve = Some(line(a, b));
                r.interval = Extent1d::from_min_max(0.0, 1.0);
                r.tolerance = 1e-5;
                h
            };
            let first = half(Point3::new(0.0, 0.0, 0.0), Point3::new(5.0, 0.0, 0.0));
            let other = half(second.0, second.1);
            fb.find_fillet_brep_edge(&k, e, body.brep(), &[first, other], true)
                .unwrap();
            (fb.fillet_edge(e).unwrap().fillet_brep_edges(), first, other)
        };
        let near = (Point3::new(5.0, 1e-8, 0.0), Point3::new(10.0, 1e-8, 0.0));
        let (edges, first, other) = found(near);
        assert_eq!(edges, vec![first, other], "both halves");
        // a curve crossing near the midpoint of the second half, its ends off the curve
        let crossing = (Point3::new(5.0, -1.0, 1e-8), Point3::new(10.0, 1.0, 1e-8));
        let (edges, first, _) = found(crossing);
        assert_eq!(edges, vec![first], "a crossing curve is not taken");
    }

    #[test]
    fn a_curve_object_handle_keeps_its_name_in_a_solve() {
        let ivl = Extent1d::from_min_max(2.0, 5.0);
        let handle = CurveObjectHandle { id: 3, ivl };
        let named = ObjRef::from(handle);
        assert_eq!((named.id(), named.kind()), (3, handle.kind()));
        assert_eq!(named.natural_interval(), handle.natural_interval());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
