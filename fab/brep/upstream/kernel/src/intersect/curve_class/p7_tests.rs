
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
