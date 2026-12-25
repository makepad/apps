
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::intersect::point_class::ClassObjectKind as K;
    use crate::surface::volume::Volume;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, K);

    impl ClassObject for H {
        fn class_kind(&self) -> K {
            self.1
        }
    }

    struct Geo {
        curves: Vec<Curve>,
    }

    impl ClassGeometry<H> for Geo {
        fn curve(&self, o: H) -> Option<&Curve> {
            self.curves.get(o.0)
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
    }

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(Line::bounded(
            Vec3::from_array(a),
            Vec3::from_array([b[0] - a[0], b[1] - a[1], b[2] - a[2]]),
            &Extent1d::from_min_max(0.0, 1.0),
            &BoundedLineOptions::default(),
        ))
    }

    fn classification(k: &Kernel, params: &[f64]) -> CurveClassification<H> {
        let mut cc = CurveClassification::new(k);
        cc.set_size(k, params.len() - 1).unwrap();
        for (i, w) in params.windows(2).enumerate() {
            cc.at_mut(i)
                .unwrap()
                .set_interval(&Extent1d::from_min_max(w[0], w[1]));
        }
        cc.set_curve(Some(H(0, K::Curve)), false);
        cc
    }

    #[test]
    fn an_isoparametric_trim_does_not_certify_its_stored_edges_hidden_bow() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NurbSurface;

        let k = Kernel::default();
        let plane = Surface::from(BSplineSurface::from_nurb(
            NurbSurface::new(
                vec![
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, NOW),
                        CPoint::new(0.0, 1.0, 0.0, NOW),
                    ],
                    vec![
                        CPoint::new(1.0, 0.0, 0.0, NOW),
                        CPoint::new(1.0, 1.0, 0.0, NOW),
                    ],
                ],
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        ));
        let trim = line([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let domain = Extent1d::from_min_max(0.0, 1.0);
        let bowed = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                [
                    (0.0, 0.0),
                    (0.125, 2e-6),
                    (0.25, 0.0),
                    (0.5, 0.0),
                    (0.75, 0.0),
                    (1.0, 0.0),
                ]
                .into_iter()
                .map(|(t, x)| CPoint::new(x, t, 0.0, NOW))
                .collect(),
                1,
                vec![0.0, 0.0, 0.125, 0.25, 0.5, 0.75, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        assert!(same_iso_support(&trim, &trim));
        for t in [0.25, 0.5, 0.75] {
            assert_eq!(bowed.evaluate_point(&k, t).unwrap().x, 0.0);
        }
        // The pcurve is the seam itself, but the stored 3D curve departs across
        // the surface by twice the vertex zone between the old sample stations.
        assert!(!native_edge_on_iso(&k, &plane, &trim, &bowed, &trim, domain, 1e-9).unwrap());
        let normal_offset = line([0.0, 0.0, 1e-5], [0.0, 1.0, 1e-5]);
        assert!(
            native_edge_on_iso(&k, &plane, &trim, &normal_offset, &trim, domain, 1e-9).unwrap()
        );

        // A genuinely curved native isoparametric seam, S(0,v) = (0,v,v^2),
        // exercises the surface chain derivatives as well as the planar case.
        let curved = Surface::from(BSplineSurface::from_nurb(
            NurbSurface::new(
                [0.0, 1.0]
                    .into_iter()
                    .map(|u| {
                        vec![
                            CPoint::new(u, 0.0, 0.0, NOW),
                            CPoint::new(u, 0.5, 0.0, NOW),
                            CPoint::new(u, 1.0, 1.0, NOW),
                        ]
                    })
                    .collect(),
                1,
                2,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            false,
        ));
        let parabola = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 0.5, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 1.0, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        assert!(native_edge_on_iso(&k, &curved, &trim, &parabola, &trim, domain, 1e-9).unwrap());
    }

    #[test]
    fn rational_isoparametric_identity_requires_the_whole_finite_image() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOZ};

        let source = line([2.0, 0.0, 0.0], [2.0, 1.0, 0.0]);
        let rational = |last_y: f64| {
            Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(
                    [(0.0, 0.5), (0.25, 2.0), (0.75, 1.0), (last_y, 4.0)]
                        .into_iter()
                        .map(|(y, w)| CPoint::new(2.0 * w, y * w, NOZ, w))
                        .collect(),
                    3,
                    vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                )
                .unwrap(),
                2,
                false,
            ))
        };
        // Unequal positive weights preserve x = 2 exactly in homogeneous form.
        assert!(same_iso_support(&source, &rational(1.0)));
        // The same infinite isoparametric support does not prove coincidence
        // with this finite source: the last endpoint extends beyond its image.
        assert!(!same_iso_support(&source, &rational(1.25)));
        // `Line::bounded` unitizes its vector, so the longer image is its domain.
        let longer = Curve::from(Line::bounded(
            Vec3::from_array([2.0, 0.0, 0.0]),
            Vec3::from_array([0.0, 1.0, 0.0]),
            &Extent1d::from_min_max(0.0, 1.25),
            &BoundedLineOptions::default(),
        ));
        assert!(!same_iso_support(&source, &longer));
    }

    #[test]
    fn isoparametric_identity_refuses_a_trim_bowing_between_three_stations() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};

        let k = Kernel::default();
        let source = line([2.0, 0.0, 0.0], [2.0, 1.0, 0.0]);
        let trim = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                [
                    (0.0, 2.0),
                    (0.125, 2.000002),
                    (0.25, 2.0),
                    (0.5, 2.0),
                    (0.75, 2.0),
                    (1.0, 2.0),
                ]
                .into_iter()
                .map(|(y, x)| CPoint::new(x, y, NOZ, NOW))
                .collect(),
                1,
                vec![0.0, 0.0, 0.125, 0.25, 0.5, 0.75, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        for t in [0.25, 0.5, 0.75] {
            assert_eq!(trim.evaluate_point(&k, t).unwrap().x, 2.0);
        }
        assert!(trim.evaluate_point(&k, 0.125).unwrap().x - 2.0 > 1e-6);
        assert!(!same_iso_support(&source, &trim));
    }

    #[test]
    fn a_seam_collinear_at_three_stations_but_not_a_ruling_gets_no_frame() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let cylinder = Surface::from(
            Cone::new_cylinder_unbounded(
                &k,
                Point3::new(0.0, 0.0, 0.0),
                Vec3::X,
                Vec3::Y,
                1.0,
                false,
                false,
            )
            .unwrap(),
        );
        // Piecewise linear: the ends and the middle lie on the ruling at angle 0, but
        // the control point at t = 1/8 is off it, in 3D and in the UV curve.
        let spike = |in_3d: bool| {
            let ctrl = [0.0, 0.125, 0.25, 0.5, 0.75, 1.0]
                .iter()
                .enumerate()
                .map(|(i, &z)| {
                    let bump = if i == 1 { 2e-3 } else { 0.0 };
                    if in_3d {
                        CPoint::new(1.0 + bump, 0.0, z, NOW)
                    } else {
                        CPoint::new(bump, z, 0.0, NOW)
                    }
                })
                .collect();
            Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(ctrl, 1, vec![0.0, 0.0, 0.125, 0.25, 0.5, 0.75, 1.0, 1.0]).unwrap(),
                3,
                false,
            ))
        };
        let (seam, uv) = (spike(true), spike(false));
        let domain = Extent1d::from_min_max(0.0, 1.0);
        assert!(ruling_frame(&k, &seam, &uv, &cylinder, domain)
            .unwrap()
            .is_none());
        // A native line on the same ruling is still granted the relief.
        let ruling = line([1.0, 0.0, 0.0], [1.0, 0.0, 1.0]);
        let uv_ruling = line([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(ruling_frame(&k, &ruling, &uv_ruling, &cylinder, domain)
            .unwrap()
            .is_some());
    }

    #[test]
    fn boundary_indices_and_mates() {
        let k = Kernel::default();
        let geo = Geo {
            curves: vec![line([0.0; 3], [1.0, 0.0, 0.0])],
        };
        let cc = classification(&k, &[0.0, 0.25, 1.0]);
        assert_eq!(cc.point_class_by_index(0).unwrap().1, 0.0);
        assert_eq!(cc.point_class_by_index(1).unwrap().1, 0.25);
        assert_eq!(cc.point_class_by_index(2).unwrap().1, 1.0);
        assert!(cc.point_class_by_index(3).is_err());
        assert!(cc.point_class_mate_by_index(&k, &geo, 0).unwrap().is_none());
        assert!(cc.point_class_mate_by_index(&k, &geo, 2).unwrap().is_none());
        assert!(cc.point_class_mate_by_index(&k, &geo, 1).unwrap().is_some());
        assert!(CurveClassification::<H>::new(&k)
            .point_class_by_index(0)
            .is_err());
    }

    #[test]
    fn crossing_face_and_touches() {
        let k = Kernel::default();
        let g = Geo { curves: Vec::new() };
        let mut cc = classification(&k, &[0.0, 0.5, 1.0]);
        let face = H(7, K::Face);
        cc.at_mut(1)
            .unwrap()
            .mid
            .set_class_object(PointClassType::Face, Some(face));
        assert!(cc.is_crossing_face(None));
        assert!(cc.is_crossing_face(Some(face)));
        assert!(!cc.is_crossing_face(Some(H(8, K::Face))));
        assert!(cc
            .point_classifies_connected_to(&g, &[])
            .unwrap()
            .is_empty());
        assert!(!cc.is_crossed_by_edge(&g).unwrap());
        assert!(cc
            .find_vertex_objects(&g, None)
            .unwrap()
            .vertices
            .is_empty());
        assert!(cc.find_edge_objects(&g, None, 3).unwrap().is_empty());
    }

    #[test]
    fn collapse_degenerate_interval() {
        let k = Kernel::default();
        let geo = Geo {
            curves: vec![line([0.0; 3], [1.0, 0.0, 0.0])],
        };
        let cause = |r: Result<()>| r.unwrap_err().intersect_failure().copied();
        let mut cc = classification(&k, &[0.0, 0.5, 0.5, 1.0]);
        assert_eq!(
            cause(cc.collapse_interval(&k, &geo, 0)),
            Some(IntersectFailure::IntervalNotDegenerate)
        );
        cc.collapse_interval(&k, &geo, 1).unwrap();
        assert_eq!(cc.size(), 2);
        let e = cc.collapse_interval(&k, &geo, 5).unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::IntervalIndexPastEnd { index: 5, size: 2 })
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        let mut only = classification(&k, &[0.0, 1.0]);
        assert_eq!(
            cause(only.collapse_interval(&k, &geo, 0)),
            Some(IntersectFailure::OnlyInterval)
        );
    }

    #[test]
    fn partial_coincidence_needs_intervals() {
        let k = Kernel::default();
        let geo = Geo {
            curves: vec![line([0.0; 3], [1.0, 0.0, 0.0])],
        };
        let cc = classification(&k, &[0.0, 1.0]);
        let r = cc.test_for_partial_coincident_edges(&k, &geo, &cc).unwrap();
        assert_eq!(r.max_partial_coin_gap, 0.0);
        assert!(r.new_curve_to_test.is_none());
    }

    /// A seam-like classification: the circle of radius 10 about the origin in the plane
    /// z = 0, whose UV curve is the same circle (the plane's UV is its x and y), and the
    /// vertex at its end.
    struct SeamGeo {
        curves: Vec<Curve>,
        plane: Surface,
        vertex: Point3,
    }

    impl ClassGeometry<H> for SeamGeo {
        fn curve(&self, o: H) -> Option<&Curve> {
            self.curves.get(o.0)
        }
        fn surface(&self, o: H) -> Option<&Surface> {
            (o.0 == 0).then_some(&self.plane)
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
        fn classification_vertex_point(&self, _vertex: H) -> Option<Point3> {
            Some(self.vertex)
        }
        fn topology_zone_tol_3d(&self, _object: H) -> Option<f64> {
            Some(1e-6)
        }
    }

    /// Whether the circle's first quarter, ending at a vertex 1e-8 from its end point
    /// along `offset` (in the end's frame: along the circle, along the plane's normal,
    /// across the circle in the plane), is a near miss; `uv1` and `s1` name the UV curve
    /// and the surface (index 1 and 0 resolve, others don't).
    fn quarter_ending_off(offset: [f64; 3], uv1: usize, s1: usize) -> bool {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;

        let k = Kernel::default();
        let circle = Curve::from(
            Ellipse::create_canonical_circle(&k, &Axis2Placement::IDENTITY, 10.0, None, None)
                .unwrap(),
        );
        let ivl = circle.natural_interval();
        let t = ivl.min() + 0.25 * (ivl.max() - ivl.min());
        let d = circle.evaluate(&k, t, 1, true, false).unwrap();
        let along = d[1].unitize().unwrap();
        let across = Vec3::Z.cross(along);
        let gap = 1e-8;
        let vertex = d[0] + (along * offset[0] + Vec3::Z * offset[1] + across * offset[2]) * gap;
        let geo = SeamGeo {
            curves: vec![circle.clone(), circle],
            plane: Surface::from(crate::surface::plane::Plane::new(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0),
            )),
            vertex,
        };
        let mut cc = classification(&k, &[ivl.min(), t]);
        cc.set_uv_curve1(Some(H(uv1, K::Curve)));
        cc.set_surface1(Some(H(s1, K::Surface)));
        let end = &mut cc.at_mut(0).unwrap().end;
        end.set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
        end.set_t_param(t, false);
        end.set_gap_3d(gap);
        cc.has_near_misses(&k, &geo, false).unwrap()
    }

    #[test]
    fn a_vertex_is_a_near_miss_of_a_curve_only_across_it_in_the_surface() {
        // across the circle within the plane: a sliver beside it
        assert!(quarter_ending_off([0.0, 0.0, 1.0], 1, 0));
        assert!(quarter_ending_off([1.0, 1.0, 1.0], 1, 0));
        // along the circle, off the plane, or both: no sliver
        assert!(!quarter_ending_off([1.0, 0.0, 0.0], 1, 0));
        assert!(!quarter_ending_off([0.0, 1.0, 0.0], 1, 0));
        assert!(!quarter_ending_off([1.0, 1.0, 0.0], 1, 0));
        // no UV curve or no surface to measure across in: the whole gap counts
        assert!(quarter_ending_off([1.0, 0.0, 0.0], 5, 0));
        assert!(quarter_ending_off([1.0, 0.0, 0.0], 1, 5));
    }

    #[test]
    fn agreement_at_three_stations_does_not_hide_a_spike_between_them() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        // A native piecewise-linear edge: every former station agrees exactly,
        // but at t = 1/8 its gap is twice the 1e-6 vertex zone.
        let edge = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.125, 2e-6, 0.0, NOW),
                    CPoint::new(0.25, 0.0, 0.0, NOW),
                    CPoint::new(0.5, 0.0, 0.0, NOW),
                    CPoint::new(0.75, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 0.125, 0.25, 0.5, 0.75, 1.0, 1.0],
            )
            .unwrap(),
            3,
            false,
        ));
        for t in [0.25, 0.5, 0.75] {
            assert_eq!(edge.evaluate_point(&k, t).unwrap().y, 0.0);
        }
        assert!(edge.evaluate_point(&k, 0.125).unwrap().y > 1e-6);
        let geo = SeamGeo {
            curves: vec![line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]), edge],
            plane: Surface::from(crate::surface::plane::Plane::new(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(-1.0, -1.0, 2.0, 1.0),
            )),
            vertex: Point3::new(0.0, 1e-8, 0.0),
        };
        let mut cc = classification(&k, &[0.0, 1.0]);
        cc.set_surface1(Some(H(0, K::Surface)));
        cc.set_uv_curve1(Some(H(0, K::Curve)));
        let ivl = cc.at_mut(0).unwrap();
        ivl.mid
            .set_class_object(PointClassType::Edge, Some(H(1, K::Edge)));
        ivl.mid.set_gap_3d(0.0);
        ivl.start
            .set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
        ivl.start.set_gap_3d(1e-8);
        assert!(cc.has_near_misses(&k, &geo, false).unwrap());
    }

    #[test]
    fn a_midpoint_coincidence_does_not_hide_a_bow_beside_the_seam() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        for normal_offset in [false, true] {
            let control = |x, offset| {
                if normal_offset {
                    CPoint::new(x, 0.0, offset, NOW)
                } else {
                    CPoint::new(x, offset, 0.0, NOW)
                }
            };
            // The edge agrees at both ends and the midpoint, but has opposite
            // bows at the quarter stations, each inside the vertex's zone.
            let bowed = Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(
                    vec![
                        control(0.0, 0.0),
                        control(1.0 / 3.0, -1e-5 / 6.0),
                        control(2.0 / 3.0, 1e-5 / 6.0),
                        control(1.0, 0.0),
                    ],
                    3,
                    vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                )
                .unwrap(),
                3,
                false,
            ));
            let geo = SeamGeo {
                curves: vec![
                    line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                    bowed,
                    line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                ],
                plane: Surface::from(crate::surface::plane::Plane::new(
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    Vec2::new(1.0, 1.0),
                    &Extent2d::from_bounds(-1.0, -1.0, 2.0, 1.0),
                )),
                vertex: Point3::new(0.0, 1e-8, 0.0),
            };
            for shared in [false, true] {
                let params: &[f64] = if shared {
                    &[-1.0, 0.0, 1.0]
                } else {
                    &[0.0, 1.0]
                };
                let mut cc = classification(&k, params);
                cc.set_uv_curve1(Some(H(2, K::Curve)));
                cc.set_surface1(Some(H(0, K::Surface)));
                let own = usize::from(shared);
                let ivl = cc.at_mut(own).unwrap();
                ivl.mid
                    .set_class_object(PointClassType::Edge, Some(H(1, K::Edge)));
                ivl.mid.set_gap_3d(0.0);
                ivl.start
                    .set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
                ivl.start.set_t_param(0.0, false);
                ivl.start.set_gap_3d(1e-8);
                if shared {
                    let end = &mut cc.at_mut(0).unwrap().end;
                    end.set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
                    end.set_t_param(0.0, false);
                    end.set_gap_3d(1e-8);
                }
                assert_eq!(
                    cc.has_near_misses(&k, &geo, false).unwrap(),
                    !normal_offset,
                    "shared={shared}, normal_offset={normal_offset}"
                );
            }
        }
    }

    #[test]
    fn a_seam_vertex_uses_its_coincident_interval_from_either_side() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;

        let k = Kernel::default();
        let mut geo = SeamGeo {
            curves: vec![
                line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            ],
            plane: Surface::from(crate::surface::plane::Plane::new(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec2::new(1.0, 1.0),
                &Extent2d::from_bounds(-1.0, -1.0, 2.0, 1.0),
            )),
            vertex: Point3::new(0.5, 1e-8, 0.0),
        };
        for coincident in [0, 1] {
            let mut cc = classification(&k, &[0.0, 0.5, 1.0]);
            cc.set_uv_curve1(Some(H(1, K::Curve)));
            cc.set_surface1(Some(H(0, K::Surface)));
            for (i, end) in [(0, true), (1, false)] {
                let ivl = cc.at_mut(i).unwrap();
                let pc = if end { &mut ivl.end } else { &mut ivl.start };
                pc.set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
                pc.set_t_param(0.5, false);
                pc.set_gap_3d(1e-8);
            }
            cc.at_mut(coincident)
                .unwrap()
                .mid
                .set_class_object(PointClassType::Edge, Some(H(0, K::Edge)));
            // The unknown interval ends at the coincident interval's own vertex,
            // within its stored zone. Visiting that interval first must not
            // turn the same shared boundary into a near miss.
            assert!(!cc.has_near_misses(&k, &geo, false).unwrap());
            geo.vertex.y = 2e-6;
            cc.at_mut(0).unwrap().end.set_gap_3d(2e-6);
            cc.at_mut(1).unwrap().start.set_gap_3d(2e-6);
            assert!(cc.has_near_misses(&k, &geo, false).unwrap());
            geo.vertex.y = 1e-8;
            cc.at_mut(0).unwrap().end.set_gap_3d(1e-8);
            cc.at_mut(1).unwrap().start.set_gap_3d(1e-8);
            // A different vertex at the same parameter does not establish
            // that this boundary ends the coincident interval.
            let ivl = cc.at_mut(coincident).unwrap();
            let boundary = if coincident == 0 {
                &mut ivl.end
            } else {
                &mut ivl.start
            };
            boundary.set_class_object(PointClassType::Vertex, Some(H(9, K::Vertex)));
            assert!(cc.has_near_misses(&k, &geo, false).unwrap());
            // Without a coincident interval the same offset is a near miss.
            cc.at_mut(coincident)
                .unwrap()
                .mid
                .set_class_object(PointClassType::Unknown, None);
            assert!(cc.has_near_misses(&k, &geo, false).unwrap());
        }
    }

    #[test]
    fn a_seam_vertex_with_a_sliver_uses_the_near_miss_threshold() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::topology::{brep::p1, Brep, VertexId};

        struct SliverGeo {
            seam: SeamGeo,
            brep: Brep,
            own_edge: EdgeId,
            vertex: VertexId,
        }

        impl ClassGeometry<H> for SliverGeo {
            fn curve(&self, o: H) -> Option<&Curve> {
                self.seam.curve(o)
            }
            fn surface(&self, o: H) -> Option<&Surface> {
                self.seam.surface(o)
            }
            fn volume(&self, _o: H) -> Option<&Volume> {
                None
            }
            fn point(&self, _o: H) -> Option<Point3> {
                None
            }
            fn topology_entity(&self, o: H) -> Option<(&Brep, EntityRef)> {
                match o {
                    H(0, K::Edge) => Some((&self.brep, EntityRef::Edge(self.own_edge))),
                    H(0, K::Vertex) => Some((&self.brep, EntityRef::Vertex(self.vertex))),
                    _ => None,
                }
            }
            fn classification_vertex_point(&self, _o: H) -> Option<Point3> {
                Some(self.seam.vertex)
            }
            fn topology_zone_tol_3d(&self, o: H) -> Option<f64> {
                self.seam.topology_zone_tol_3d(o)
            }
        }

        let mut k = Kernel::default();
        // Use the box's shared vertices and faces for the classification fixture.
        let mut brep =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .unwrap();
        let own_edge = p1::edges(&brep, None).unwrap()[0];
        let vertex = brep.edge(own_edge).unwrap().vertices[1];
        let faces = edge::faces(&brep, own_edge, None).unwrap();
        let adjacent = vertex::edges(&brep, vertex, None)
            .unwrap()
            .into_iter()
            .find(|&id| {
                id != own_edge
                    && edge::faces(&brep, id, None)
                        .unwrap()
                        .iter()
                        .any(|f| faces.contains(f))
            })
            .unwrap();
        let seam_curve = line([0.0; 3], [1.0, 0.0, 0.0]);
        let own = brep.edge_mut(own_edge).unwrap();
        own.interval = seam_curve.natural_interval();
        own.curve = Some(seam_curve.clone());

        let gap = 1e-8;
        let mut geo = SliverGeo {
            seam: SeamGeo {
                curves: vec![seam_curve.clone(), seam_curve],
                plane: Surface::from(crate::surface::plane::Plane::new(
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    Vec2::new(1.0, 1.0),
                    &Extent2d::from_bounds(-1.0, -1.0, 2.0, 2.0),
                )),
                vertex: Point3::new(1.0, gap, 0.0),
            },
            brep,
            own_edge,
            vertex,
        };

        let mut cc = classification(&k, &[0.0, 1.0]);
        cc.set_uv_curve1(Some(H(1, K::Curve)));
        cc.set_surface1(Some(H(0, K::Surface)));
        let interval = cc.at_mut(0).unwrap();
        interval
            .mid
            .set_class_object(PointClassType::Edge, Some(H(0, K::Edge)));
        interval.mid.set_gap_3d(0.0);
        interval
            .end
            .set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
        interval.end.set_t_param(1.0, false);
        interval.end.set_gap_3d(gap);

        for (far_y, expected) in [(0.5, false), (2e-8, true)] {
            let curve = line([1.0, gap, 0.0], [0.0, far_y, 0.0]);
            let edge = geo.brep.edge_mut(adjacent).unwrap();
            edge.interval = curve.natural_interval();
            edge.curve = Some(curve);
            assert_eq!(cc.has_near_misses(&k, &geo, false).unwrap(), expected);
        }
    }

    #[test]
    fn canonical_line_seam_edge_on_cylinder_proves_coincidence_over_edge_interval() {
        use crate::nurbs::b_spline_surface::p1::SurfParamType;
        use crate::surface::cone::Cone;
        use crate::topology::Edge;

        struct CylSeamGeo {
            curves: Vec<Curve>,
            surface: Surface,
            brep: Brep,
            edge: EdgeId,
            vertex: Point3,
        }

        impl ClassGeometry<H> for CylSeamGeo {
            fn curve(&self, o: H) -> Option<&Curve> {
                self.curves.get(o.0)
            }
            fn surface(&self, o: H) -> Option<&Surface> {
                (o.0 == 0).then_some(&self.surface)
            }
            fn volume(&self, _o: H) -> Option<&Volume> {
                None
            }
            fn point(&self, _o: H) -> Option<Point3> {
                None
            }
            fn topology_entity(&self, o: H) -> Option<(&Brep, EntityRef)> {
                (o == H(0, K::Edge)).then_some((&self.brep, EntityRef::Edge(self.edge)))
            }
            fn classification_vertex_point(&self, _vertex: H) -> Option<Point3> {
                Some(self.vertex)
            }
            fn topology_zone_tol_3d(&self, _object: H) -> Option<f64> {
                Some(1e-5)
            }
        }

        let k = Kernel::default();
        let origin = Point3::new(-60.0, -200.0, 160.0);
        let mut cyl = Cone::new_cylinder_bounded(
            origin,
            Vec3::X,
            Vec3::Y,
            2.25,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let surface = Surface::from(cyl);
        let seam = surface
            .create_seam_curve(&k, SurfParamType::U, true)
            .unwrap()
            .unwrap();
        let seam_uv = seam.uv_curve().clone();
        let seam_curve = Curve::from(seam);

        // An unbounded canonical line (natural interval +-1_234_567) used over the
        // finite trimmed seam edge interval [0.5, 3.0], as imported from a flat record.
        let seam_origin = Point3::new(-57.75, -200.0, 160.0);
        let edge_curve = Curve::from(Line::create_canonical(seam_origin, Vec3::Z));
        let mut brep = Brep::new();
        let edge = brep
            .add_edge_record(Edge {
                vertices: [VertexId::from_index(0), VertexId::from_index(0)],
                edgeuses: Vec::new(),
                interval: Extent1d::from_min_max(0.5, 3.0),
                tolerance: 1e-5,
                curve: Some(edge_curve),
            })
            .unwrap();

        let split = 0.5 / 3.0;
        let mut geo = CylSeamGeo {
            curves: vec![seam_curve, seam_uv],
            surface,
            brep,
            edge,
            vertex: Point3::new(-57.75, -200.0 + 1e-8, 160.5),
        };
        let mut cc = classification(&k, &[0.0, split, 1.0]);
        cc.set_uv_curve1(Some(H(1, K::Curve)));
        cc.set_surface1(Some(H(0, K::Surface)));
        for (i, end) in [(0, true), (1, false)] {
            let ivl = cc.at_mut(i).unwrap();
            let pc = if end { &mut ivl.end } else { &mut ivl.start };
            pc.set_class_object(PointClassType::Vertex, Some(H(0, K::Vertex)));
            pc.set_t_param(split, false);
            pc.set_gap_3d(1e-8);
        }
        cc.at_mut(1)
            .unwrap()
            .mid
            .set_class_object(PointClassType::Edge, Some(H(0, K::Edge)));

        // The adjacent Out/Unknown interval [0, split] ends at the trimmed seam edge's
        // vertex. Evaluating the canonical line over edge.interval ([0.5, 3.0]) proves
        // coincidence and grants the 1e-5 vertex-zone tolerance.
        assert!(!cc.has_near_misses(&k, &geo, false).unwrap());

        // Past the vertex zone, the vertex is still a near miss.
        geo.vertex.y = -200.0 + 2e-5;
        cc.at_mut(0).unwrap().end.set_gap_3d(2e-5);
        cc.at_mut(1).unwrap().start.set_gap_3d(2e-5);
        assert!(cc.has_near_misses(&k, &geo, false).unwrap());

        // A canonical line slanted out of the 1e-9 strip within edge.interval gets no relief.
        geo.vertex.y = -200.0 + 1e-8;
        cc.at_mut(0).unwrap().end.set_gap_3d(1e-8);
        cc.at_mut(1).unwrap().start.set_gap_3d(1e-8);
        geo.brep.edge_mut(edge).unwrap().curve = Some(Curve::from(Line::create_canonical(
            seam_origin,
            Vec3::new(0.0, 1e-7, 1.0),
        )));
        assert!(cc.has_near_misses(&k, &geo, false).unwrap());
    }

    #[test]
    fn swapped_uv_cylinder_seam_gets_a_ruling_frame() {
        use crate::nurbs::b_spline_surface::p1::SurfParamType;
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let mut cyl = Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            2.25,
            0.0,
            360.0,
            3.0,
            true,
            false,
            false,
        );
        cyl.make_nurb(&k).unwrap();
        let surface = Surface::from(cyl);
        let seam = surface
            .create_seam_curve(&k, SurfParamType::V, true)
            .unwrap()
            .unwrap();
        let uv = seam.uv_curve().clone();
        let domain = seam.natural_interval();
        assert!(ruling_frame(&k, &Curve::from(seam), &uv, &surface, domain)
            .unwrap()
            .is_some());
    }

    /// solidcraft#28439: on a large, off-origin, obliquely oriented cylinder (`r = 5000`,
    /// `height = 30000`), `ruling_frame` derives the exact analytic meridian plane so
    /// `native_curve_in_strip` proves the seam line lies within `1e-9` and still disproves
    /// a line displaced across the seam by `5e-9`.
    #[test]
    fn large_off_origin_rotated_cylinder_seam_proves_coincident_and_rejects_near_miss() {
        use crate::nurbs::b_spline_surface::p1::SurfParamType;
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let origin = Point3::new(50_000.0, -40_000.0, 30_000.0);
        // Orthonormal frame rotated obliquely about (1, 1, 1).
        let x_axis = Vec3::new(1.0 / 3.0, 2.0 / 3.0, -2.0 / 3.0);
        let y_axis = Vec3::new(2.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0);
        let z_axis = x_axis.cross(y_axis);
        let radius = 5_000.0;
        let height = 30_000.0;

        let mut cyl = Cone::new_cylinder_bounded(
            origin, x_axis, y_axis, radius, 0.0, 360.0, height, false, false, false,
        );
        cyl.make_nurb(&k).unwrap();
        let cone_copy = cyl.clone();
        let surface = Surface::from(cyl);
        let seam = surface
            .create_seam_curve(&k, SurfParamType::U, true)
            .unwrap()
            .unwrap();
        let uv = seam.uv_curve().clone();
        let domain = seam.natural_interval();
        let (frame_origin, across) = ruling_frame(&k, &Curve::from(seam), &uv, &surface, domain)
            .unwrap()
            .expect("exact analytic meridian frame");

        let threshold = EFF_ZERO * 1000.0; // 1e-9
        let seam_start = origin + x_axis * radius;
        let seam_end = seam_start + z_axis * height;
        let exact_line = line(
            [seam_start.x, seam_start.y, seam_start.z],
            [seam_end.x, seam_end.y, seam_end.z],
        );
        assert_eq!(
            native_curve_in_strip(
                &exact_line,
                exact_line.natural_interval(),
                frame_origin,
                across,
                threshold,
            ),
            Some(true),
            "exact seam line on r=5000 off-origin cylinder must prove inside 1e-9 strip"
        );

        let offset_start = seam_start + y_axis * 5e-9;
        let offset_end = seam_end + y_axis * 5e-9;
        let beside_line = line(
            [offset_start.x, offset_start.y, offset_start.z],
            [offset_end.x, offset_end.y, offset_end.z],
        );
        assert_eq!(
            native_curve_in_strip(
                &beside_line,
                beside_line.natural_interval(),
                frame_origin,
                across,
                threshold,
            ),
            Some(false),
            "line 5e-9 across the seam must still disprove coincidence"
        );

        // Seam whose far end sits ~2.5e-8 off the analytic meridian plane (still inside
        // MARGIN * (1 + |p2 - O|) ≈ 3.04e-8 at this scale): analytic_cone_meridian_frame
        // must carry that seam offset into the returned origin so a line on the analytic
        // plane no longer proves coincident within 1e-9.
        let (shifted_origin, shifted_across) = analytic_cone_meridian_frame(
            &k,
            &cone_copy,
            &uv,
            domain,
            seam_start,
            seam_end + y_axis * 2.5e-8,
        )
        .unwrap()
        .expect("shifted seam still within MARGIN * (1 + |p - O|) of analytic meridian");
        assert_ne!(
            native_curve_in_strip(
                &exact_line,
                exact_line.natural_interval(),
                shifted_origin,
                shifted_across,
                threshold,
            ),
            Some(true),
            "seam shifted 2.5e-8 off the meridian plane must not prove analytic-plane line coincident"
        );
    }

    /// solidcraft#31833: on a small-radius (`r = 5`), far-from-origin (`(100_000, -200_000, 50_000)`)
    /// cylinder (both axis-aligned and obliquely oriented), NURB normal cancellation across stations
    /// exceeds `1e-12`, so `ruling_frame` must derive the exact analytic meridian frame before
    /// sampling NURB normals, proving the exact seam line coincident within `1e-9` while still
    /// rejecting a line `5e-9` across the seam and carrying a `2.5e-8` seam offset into `origin`.
    #[test]
    fn small_far_from_origin_cylinder_seam_proves_coincident_and_rejects_near_miss() {
        use crate::nurbs::b_spline_surface::p1::SurfParamType;
        use crate::surface::cone::Cone;

        let k = Kernel::default();
        let origin = Point3::new(99_985.0, -200_000.0, 50_000.0);
        let a = 0.6131_f64;
        let (ca, sa) = (crate::math::det::cos(a), crate::math::det::sin(a));
        let cases = [
            (
                "axis-aligned",
                Vec3::new(0.0, ca, sa),
                Vec3::new(0.0, -sa, ca),
            ),
            (
                "oblique",
                Vec3::new(1.0 / 3.0, 2.0 / 3.0, -2.0 / 3.0),
                Vec3::new(2.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0),
            ),
        ];

        let radius = 5.0;
        let height = 30.0;
        let threshold = EFF_ZERO * 1000.0; // 1e-9

        for (label, x_axis, y_axis) in cases {
            let z_axis = x_axis.cross(y_axis);
            let mut cyl = Cone::new_cylinder_bounded(
                origin, x_axis, y_axis, radius, 0.0, 360.0, height, false, false, false,
            );
            cyl.make_nurb(&k).unwrap();
            let cone_copy = cyl.clone();
            let surface = Surface::from(cyl);
            let seam = surface
                .create_seam_curve(&k, SurfParamType::U, true)
                .unwrap()
                .unwrap();
            let uv = seam.uv_curve().clone();
            let domain = seam.natural_interval();
            let (frame_origin, across) =
                ruling_frame(&k, &Curve::from(seam), &uv, &surface, domain)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{label}: expected exact analytic meridian frame"));

            let seam_start = origin + x_axis * radius;
            let seam_end = seam_start + z_axis * height;
            let exact_line = line(
                [seam_start.x, seam_start.y, seam_start.z],
                [seam_end.x, seam_end.y, seam_end.z],
            );
            assert_eq!(
                native_curve_in_strip(
                    &exact_line,
                    exact_line.natural_interval(),
                    frame_origin,
                    across,
                    threshold,
                ),
                Some(true),
                "{label}: exact seam line on r=5 far cylinder must prove inside 1e-9 strip"
            );

            let offset_start = seam_start + y_axis * 5e-9;
            let offset_end = seam_end + y_axis * 5e-9;
            let beside_line = line(
                [offset_start.x, offset_start.y, offset_start.z],
                [offset_end.x, offset_end.y, offset_end.z],
            );
            assert_eq!(
                native_curve_in_strip(
                    &beside_line,
                    beside_line.natural_interval(),
                    frame_origin,
                    across,
                    threshold,
                ),
                Some(false),
                "{label}: line 5e-9 across the seam must still disprove coincidence"
            );

            let (shifted_origin, shifted_across) = analytic_cone_meridian_frame(
                &k,
                &cone_copy,
                &uv,
                domain,
                seam_start,
                seam_end + y_axis * 2.5e-8,
            )
            .unwrap()
            .unwrap_or_else(|| {
                panic!("{label}: shifted seam still within MARGIN * (1 + |p|) of analytic meridian")
            });
            assert_ne!(
                native_curve_in_strip(
                    &exact_line,
                    exact_line.natural_interval(),
                    shifted_origin,
                    shifted_across,
                    threshold,
                ),
                Some(true),
                "{label}: seam shifted 2.5e-8 off meridian must not prove analytic-plane line coincident"
            );
        }
    }

    /// A full circle of radius `r` about `centre` in the plane through `centre` spanned by
    /// x and z, its seam (angle 0) at `centre + r x`: a torus's meridian.
    fn meridian(k: &Kernel, centre: Point3, r: f64, rz: f64) -> Curve {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let domain = Extent1d::from_min_max(0.0, 360.0);
        let ellipse = Ellipse::new(
            k,
            centre,
            Vec3::X,
            Vec3::Z,
            domain,
            r,
            rz,
            &EllipseOptions::default(),
        );
        Curve::from(ellipse.unwrap())
    }

    /// #27212: a torus of radii 300 and 80 cut by a plane 1e-5 beside its axis meets the plane
    /// in two curves 1e-5 beside two of its meridians, the seams of its faces. The meridian
    /// of radius 80 at y = 0 and the circle beside it at y = -1e-5, at the cut's tolerance
    /// 2e-5: the proof of the whole circle at once needs more pieces than its limit and
    /// proves nothing, as `CleanupAndValidate` met it on every pass once its first interval
    /// had grown that long. Grown by 15 degrees a pass through [`SeamProofs`], as the
    /// interval grows there, each pass proves only its new 15 degrees, and the whole circle
    /// is proved: a piece within the tolerance stays within it.
    #[test]
    fn a_seam_run_grown_pass_by_pass_is_proved_by_its_new_part() {
        let k = Kernel::default();
        let seam = meridian(&k, Point3::new(300.0, 0.0, 0.0), 80.0, 80.0);
        let beside = meridian(&k, Point3::new(300.0, -1e-5, 0.0), 80.0, 80.0);
        let all = seam.natural_interval();
        // the parameter `degrees` round from the seam
        let at = |degrees: f64| all.min() + all.length() * degrees / 360.0;
        let tol = 2e-5;
        // the limit of the whole proof
        assert!(!beside.proved_near(&k, &all, &seam, &all, tol, &[]).unwrap());
        let run = SeamRun {
            curve: Some(H(1, K::Curve)),
            edge: H(0, K::Edge),
            tolerance: tol,
        };
        let mut proofs = SeamProofs::default();
        for step in 1..=24_u32 {
            let to = 15.0 * f64::from(step);
            let interval = Extent1d::from_min_max(all.min(), at(to));
            let proved = SeamProofs::proved_near(
                Some(&mut proofs),
                &k,
                run,
                (&beside, &interval),
                (&seam, &all),
            )
            .unwrap();
            assert!(proved, "[0, {to}]");
        }
        assert_eq!(proofs.stretches, vec![(run, all)]);
        // a run inside what is proved needs no proof; under another tolerance it is its own
        let inside = Extent1d::from_min_max(at(100.0), at(200.0));
        assert!(SeamProofs::proved_near(
            Some(&mut proofs),
            &k,
            run,
            (&beside, &inside),
            (&seam, &all)
        )
        .unwrap());
        let tighter = SeamRun {
            tolerance: 5e-6,
            ..run
        };
        assert!(!SeamProofs::proved_near(
            Some(&mut proofs),
            &k,
            tighter,
            (&beside, &inside),
            (&seam, &all)
        )
        .unwrap());
        assert_eq!(proofs.stretches, vec![(run, all)]);
    }

    /// #27212: a run proved over a prefix is not proved past where its curve leaves the
    /// tolerance. An ellipse of radii 80 and 80.001 (along z) 1e-5 beside the meridian of
    /// [`a_seam_run_grown_pass_by_pass_is_proved_by_its_new_part`] lies 1e-5 from it at its
    /// seam and about 1e-3 at 90 degrees: [0, 1] is proved, [0, 90] is not, and the stretch
    /// proved stays [0, 1], so [0, 0.5] is still proved and [0, 90] still is not (its gap is
    /// the one that failed). A run of no length at 90 degrees, or one inside out, is proved
    /// whole, which fails, and nothing is recorded.
    #[test]
    fn a_seam_run_past_its_curves_tolerance_is_not_proved_by_its_prefix() {
        let k = Kernel::default();
        let seam = meridian(&k, Point3::new(300.0, 0.0, 0.0), 80.0, 80.0);
        let leaving = meridian(&k, Point3::new(300.0, -1e-5, 0.0), 80.0, 80.001);
        let all = seam.natural_interval();
        // the parameter `degrees` round from the seam
        let at = |degrees: f64| all.min() + all.length() * degrees / 360.0;
        let run = SeamRun {
            curve: Some(H(1, K::Curve)),
            edge: H(0, K::Edge),
            tolerance: 2e-5,
        };
        let mut proofs = SeamProofs::default();
        let proved = |to: f64, proofs: &mut SeamProofs<H>| {
            let interval = Extent1d::from_min_max(all.min(), at(to));
            SeamProofs::proved_near(Some(proofs), &k, run, (&leaving, &interval), (&seam, &all))
                .unwrap()
        };
        assert!(proved(1.0, &mut proofs));
        assert!(!proved(90.0, &mut proofs));
        assert_eq!(
            proofs.stretches,
            vec![(run, Extent1d::from_min_max(all.min(), at(1.0)))]
        );
        assert!(proved(0.5, &mut proofs));
        assert!(!proved(90.0, &mut proofs));
        // a run of no length, or inside out, is proved whole (here: not) and not recorded
        for interval in [
            Extent1d::from_min_max(at(90.0), at(90.0)),
            Extent1d::from_raw(at(20.0), at(10.0)),
            Extent1d::from_raw(f64::NAN, at(10.0)),
        ] {
            let proved = SeamProofs::proved_near(
                Some(&mut proofs),
                &k,
                run,
                (&leaving, &interval),
                (&seam, &all),
            )
            .unwrap();
            assert!(!proved, "{interval:?}");
        }
        assert_eq!(
            proofs.stretches,
            vec![(run, Extent1d::from_min_max(all.min(), at(1.0)))]
        );
    }

    /// #27212: a run over two stretches already proved and the gap between them is proved by
    /// the gap: the circle 1e-5 beside the meridian of
    /// [`a_seam_run_grown_pass_by_pass_is_proved_by_its_new_part`] proved over [0, 10] and
    /// [20, 30] degrees, then over [5, 25], leaves one stretch, [0, 30]; a stretch of
    /// another run (another edge) is kept apart.
    #[test]
    fn a_seam_run_across_two_proved_stretches_joins_them() {
        let k = Kernel::default();
        let seam = meridian(&k, Point3::new(300.0, 0.0, 0.0), 80.0, 80.0);
        let beside = meridian(&k, Point3::new(300.0, -1e-5, 0.0), 80.0, 80.0);
        let all = seam.natural_interval();
        let at = |degrees: f64| all.min() + all.length() * degrees / 360.0;
        let run = SeamRun {
            curve: Some(H(1, K::Curve)),
            edge: H(0, K::Edge),
            tolerance: 2e-5,
        };
        let elsewhere = SeamRun {
            edge: H(2, K::Edge),
            ..run
        };
        let mut proofs = SeamProofs::default();
        let mut prove = |seam_run: SeamRun<H>, from: f64, to: f64| {
            let interval = Extent1d::from_min_max(at(from), at(to));
            SeamProofs::proved_near(
                Some(&mut proofs),
                &k,
                seam_run,
                (&beside, &interval),
                (&seam, &all),
            )
            .unwrap()
        };
        assert!(prove(run, 0.0, 10.0));
        assert!(prove(elsewhere, 0.0, 10.0));
        assert!(prove(run, 20.0, 30.0));
        assert!(prove(run, 5.0, 25.0));
        let mut held: Vec<_> = proofs
            .stretches
            .iter()
            .map(|&(r, e)| (r.edge.0, e))
            .collect();
        held.sort_by_key(|&(edge, _)| edge);
        assert_eq!(
            held,
            vec![
                (0, Extent1d::from_min_max(at(0.0), at(30.0))),
                (2, Extent1d::from_min_max(at(0.0), at(10.0)))
            ]
        );
    }

    #[test]
    fn onto_seam_keeps_closed_sphere_pole_vertex_on_pole() {
        use crate::primitive::api_primitives::create_sphere;
        let mut k = Kernel::default();
        let center = Point3::new(50.0, 0.0, 0.0);
        let r = 2.5;
        let ball = create_sphere(&mut k, center, r).unwrap();
        let north = Point3::new(50.0, 0.0, r);
        let pole_v = ball
            .vertex_list()
            .iter()
            .copied()
            .find(|&v| ball.vertex(v).unwrap().point.distance(north) < 1e-9)
            .expect("north pole vertex");
        let off_pole = Point3::new(50.0 + 3.74e-6, 1.0e-8, r - 2.8e-12);
        let kept = onto_seam(&k, &ball, pole_v, off_pole).unwrap();
        assert_eq!(kept, ball.vertex(pole_v).unwrap().point);
    }

    /// Test geometry for a fillet's two edges: one B-rep and edge per handle.
    struct PairGeo {
        breps: [Brep; 2],
        edges: [EdgeId; 2],
    }

    impl ClassGeometry<H> for PairGeo {
        fn curve(&self, _o: H) -> Option<&Curve> {
            None
        }
        fn surface(&self, _o: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _o: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _o: H) -> Option<Point3> {
            None
        }
        fn topology_entity(&self, o: H) -> Option<(&Brep, EntityRef)> {
            Some((self.breps.get(o.0)?, EntityRef::Edge(*self.edges.get(o.0)?)))
        }
    }

    impl ClassGeometryMut<H> for PairGeo {
        fn curve_mut(&mut self, _o: H) -> Option<&mut Curve> {
            None
        }
        fn topology_entity_mut(&mut self, o: H) -> Option<(&mut Brep, EntityRef)> {
            let e = *self.edges.get(o.0)?;
            Some((self.breps.get_mut(o.0)?, EntityRef::Edge(e)))
        }
    }

    fn point_at(k: &Kernel, c: &Curve, t: f64) -> Point3 {
        c.evaluate(k, t, 1, true, true).expect("evaluation")[0]
    }

    /// The first closed edge of a body (a circle of a cylinder), with its curve and interval.
    fn closed_edge(k: &Kernel, b: &Brep) -> (EdgeId, Curve, Extent1d) {
        for &e in b.edge_list() {
            let (Ok(Some(c)), Ok(ivl)) = (edge::curve(b, e), edge::interval(b, e)) else {
                continue;
            };
            let at = |t: f64| {
                c.evaluate(k, t, 1, true, true)
                    .ok()
                    .and_then(|v| v.first().copied())
            };
            if let (Some(p), Some(q)) = (at(ivl.min()), at(ivl.max())) {
                if ivl.max() > ivl.min() && p.distance(q) < 1e-9 {
                    return (e, c.copy(k).expect("a copy of the circle"), ivl);
                }
            }
        }
        panic!("a cylinder has a closed edge");
    }

    /// Fillet geometry of `this` edge from a closed `other` edge: `other` is a circle of
    /// radius 10 whose seam is at `seam`; `this` is a quarter of a circle of radius 9
    /// that is tangent to it at the seam, so it starts (or ends) on the seam but its
    /// midpoint is 0.27 off `other`. Returns the seam, the centre of `other` and the
    /// curve `this` gets, sampled at 0, 1/4, 1/2, 3/4 and 1 of its interval.
    fn quarter_arc_result(reversed: bool, seam_at_end: bool) -> (Point3, Point3, [Point3; 5]) {
        use crate::primitive::api_primitives::create_cylinder;
        let mut k = Kernel::default();
        let origin = Point3::new(0.0, 0.0, 0.0);
        let a = create_cylinder(&mut k, origin, 10.0, 5.0).expect("cylinder");
        let (a_edge, a_curve, a_ivl) = closed_edge(&k, &a);
        let seam = point_at(&k, &a_curve, a_ivl.min());
        let across = point_at(&k, &a_curve, 0.5 * (a_ivl.min() + a_ivl.max()));
        let centre = (seam + across) * 0.5;
        // the smaller circle, moved so that its own seam is the larger one's
        let b0 = create_cylinder(&mut k, origin, 9.0, 5.0).expect("cylinder");
        let (_, c0, i0) = closed_edge(&k, &b0);
        let shift = seam - point_at(&k, &c0, i0.min());
        let mut b = create_cylinder(&mut k, shift, 9.0, 5.0).expect("cylinder");
        let (b_edge, mut b_curve, b_ivl) = closed_edge(&k, &b);
        // reversed: `this` runs against `other`'s direction
        if reversed {
            b_curve
                .reverse_parameterization(&k, &b_ivl)
                .expect("reversed circle");
        }
        let quarter = 0.25 * (b_ivl.max() - b_ivl.min());
        let this_ivl = if seam_at_end {
            Extent1d::from_min_max(b_ivl.max() - quarter, b_ivl.max())
        } else {
            Extent1d::from_min_max(b_ivl.min(), b_ivl.min() + quarter)
        };
        b.edge_mut(b_edge).expect("edge").curve = Some(b_curve);
        edge::set_interval(&mut b, b_edge, &this_ivl).expect("interval");

        let classification = |i: usize, ivl: &Extent1d| {
            let mut cc = CurveClassification::new(&k);
            cc.set_fillet_data(Some(H(1 - i, K::Other)), true);
            cc.set_size(&k, 1).expect("one interval");
            let slot = cc.at_mut(0).expect("interval 0");
            slot.set_interval(ivl);
            slot.mid
                .set_class_object(PointClassType::Edge, Some(H(i, K::Edge)));
            cc
        };
        let other_cc = classification(0, &a_ivl);
        let this_cc = classification(1, &this_ivl);
        let mut geo = PairGeo {
            breps: [a, b],
            edges: [a_edge, b_edge],
        };
        set_do_filleting_geometry_mut(&k, &mut geo, 0, &this_cc, Some(&other_cc), 4)
            .expect("fillet geometry");
        let got = edge::curve(&geo.breps[1], b_edge)
            .expect("edge")
            .expect("a curve");
        let ivl = edge::interval(&geo.breps[1], b_edge).expect("interval");
        let at = |f: f64| point_at(&k, got, ivl.min() + f * (ivl.max() - ivl.min()));
        (seam, centre, [0.0, 0.25, 0.5, 0.75, 1.0].map(at))
    }

    /// The arc a fillet's edge gets from a closed edge's seam is the short one into the
    /// arc, whichever way it runs. `this` starts (or ends) at the seam, within tolerance
    /// of both ends of the closed edge, and its midpoint is off the closed edge by more
    /// than the tolerance, so the midpoint correction (#3683) does not apply and the
    /// representative is the guess alone. By endpoint order alone (as before) a reversed
    /// arc that starts at the seam gets the start end (parameter 0) and one that ends at
    /// the seam gets the end end, which trims the complementary three quarters of the
    /// circle. The two unreversed cases are unchanged by the direction test.
    #[test]
    fn a_closed_seam_takes_the_end_of_the_other_curve_that_the_arc_runs_into() {
        for (reversed, seam_at_end) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let (seam, centre, pts) = quarter_arc_result(reversed, seam_at_end);
            let case = format!("reversed {reversed}, seam at end {seam_at_end}");
            // the result is an arc of the closed curve (radius 10 about its centre)
            for p in pts {
                assert!(
                    (p.distance(centre) - 10.0).abs() < 1e-6,
                    "{case}: {p:?} off the curve"
                );
            }
            // it keeps the seam at its seam end
            let seam_end = if seam_at_end { pts[4] } else { pts[0] };
            assert!(
                seam_end.distance(seam) < 1e-5,
                "{case}: seam end {seam_end:?}"
            );
            // and is the short arc (about 84 degrees; its midpoint is 7.2 from the seam,
            // the complementary arc's 18.7)
            let d = pts[2].distance(seam);
            assert!(
                d < 10.0,
                "{case}: the complementary arc, midpoint {d} from the seam"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
