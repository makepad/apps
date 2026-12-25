
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    #[test]
    fn point_single_hit() {
        let pts = [p(0.0, 0.0, 0.0), p(5.0, 0.0, 0.0), p(0.001, 0.0, 0.0)];
        let m = find_first_point_within_tol_to_pnt(&pts, 0, 0.01).unwrap();
        assert!(m.found);
        assert_eq!(m.index, 2);
        assert!((m.closest_distance - 0.001).abs() < 1e-15);
        assert!((m.second_closest_distance - 5.0).abs() < 1e-15);
    }

    #[test]
    fn point_double_hit_is_accepted() {
        let pts = [p(0.0, 0.0, 0.0), p(0.001, 0.0, 0.0), p(-0.001, 0.0, 0.0)];
        let m = find_first_point_within_tol_to_pnt(&pts, 0, 0.01).unwrap();
        assert!(m.found);
        assert_eq!(m.index, 1);
        assert_eq!(m.closest_distance, m.second_closest_distance);
    }

    #[test]
    fn point_alone() {
        let m = find_first_point_within_tol_to_pnt(&[p(1.0, 2.0, 3.0)], 0, 1.0).unwrap();
        assert!(!m.found);
        assert_eq!(m.index, 0);
        assert_eq!(m.closest_distance, BIG_DOUBLE.sqrt());
        assert_eq!(m.second_closest_distance, BIG_DOUBLE.sqrt());
    }

    #[test]
    fn point_bad_target() {
        assert!(find_first_point_within_tol_to_pnt(&[p(1.0, 2.0, 3.0)], 1, 1.0).is_err());
        assert!(find_first_point_within_tol_to_pnt(&[], 0, 1.0).is_err());
    }

    #[test]
    fn vertex_empty_list() {
        let brep = Brep::new();
        let m = find_first_vertex_within_tol_to_pnt(&brep, &[], p(0.0, 0.0, 0.0), 1.0).unwrap();
        assert_eq!(
            m,
            VertexMatch {
                found: false,
                index: NO_VERTEX_INDEX,
                distance: BIG_DOUBLE
            }
        );
    }

    #[test]
    fn unported_paths() {
        let mut brep = Brep::new();
        let a = brep.add_vertex(p(0.0, 0.0, 0.0)).unwrap();
        let b = brep.add_vertex(p(1.0, 0.0, 0.0)).unwrap();
        let e = brep.add_edge(a, b).unwrap();
        // vertex tolerances are ported (topology.vertex): the vertex at the point is found
        let r = find_first_vertex_within_tol_to_pnt(&brep, &[a], p(0.0, 0.0, 0.0), 1.0).unwrap();
        assert!(r.found);
        assert_eq!(r.index, 0);
        // the edge's own line: skipped when it is the curve's owner
        let line = Curve::from(crate::curve::line::Line::from_points(
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            3,
        ));
        brep.edge_mut(e).unwrap().curve = Some(line.clone());
        brep.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        let k = Kernel::default();
        let mut q = CoincidentEdgeQuery {
            start_vertex: a,
            end_vertex: b,
            curve: &line,
            curve_owner: None,
            interval: Extent1d::from_min_max(0.0, 1.0),
            tolerance: 1e-6,
        };
        // the curve evaluations are ported: a bare edge (no edge uses) fails in
        // SmEdge::GetVertex, not on an unported callee
        let r = find_coincident_edge(&k, &brep, &q, &[e], 0);
        assert!(matches!(r, Err(SolidError::InvalidInput { .. })));
        assert_eq!(find_coincident_edge(&k, &brep, &q, &[e], 1).unwrap(), None);
        q.curve_owner = Some(e);
        assert_eq!(find_coincident_edge(&k, &brep, &q, &[e], 0).unwrap(), None);
        // the edge's line is the nearest (and only) edge: the drop finds its start
        let hit = find_edge(&k, &brep, p(0.0, 0.0, 0.0)).unwrap().unwrap();
        assert_eq!(hit.index, 0);
        assert!(hit.parameter.abs() < 1e-12);
        // the B-rep box is ported (query.brep): the cache builds and, without faces,
        // the solve finds none
        let r = find_face(
            &Kernel::default(),
            &mut brep,
            BrepId::from_index(7),
            p(0.0, 0.0, 0.0),
            &crate::topology::brep_cache::arena_identity,
            &|_| None,
        );
        assert!(matches!(r, Ok(None)), "{r:?}");
    }

    /// The unit box's edge from the origin to (1, 0, 0), its vertices and a face of it.
    fn box_edge(k: &mut Kernel) -> (Brep, EdgeId, VertexId, VertexId, FaceId) {
        let brep =
            crate::primitive::api_primitives::create_box(k, Point3::ZERO, 1.0, 1.0, 1.0).unwrap();
        let at = |v: VertexId, x: f64| {
            let q = brep.vertex(v).unwrap().point;
            q.distance(p(x, 0.0, 0.0)) < 1e-12
        };
        let e = crate::topology::brep::p1::edges(&brep, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let s = crate::topology::edge::start_vertex(&brep, e)
                    .unwrap()
                    .unwrap();
                let t = crate::topology::edge::end_vertex(&brep, e)
                    .unwrap()
                    .unwrap();
                (at(s, 0.0) && at(t, 1.0)) || (at(s, 1.0) && at(t, 0.0))
            })
            .unwrap();
        let s = crate::topology::edge::start_vertex(&brep, e)
            .unwrap()
            .unwrap();
        let t = crate::topology::edge::end_vertex(&brep, e)
            .unwrap()
            .unwrap();
        let (a, b) = if at(s, 0.0) { (s, t) } else { (t, s) };
        let face = crate::topology::vertex::faces(&brep, a).unwrap()[0];
        (brep, e, a, b, face)
    }

    /// #19045 review: a query curve the proof cannot enclose (a composite curve, which does
    /// not even evaluate) is no edge's: the answer is no match, not the error of reading
    /// its ends for the vertices' balls.
    #[test]
    fn a_curve_the_proof_cannot_enclose_matches_no_edge() {
        let mut k = Kernel::default();
        let (brep, e, a, b, face) = box_edge(&mut k);
        let line = Curve::from(crate::curve::line::Line::from_points(
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            3,
        ));
        let composite = Curve::from(
            crate::curve::composite_curve::p1::CompositeCurve::with_curves(
                3,
                vec![line],
                false,
                None,
                None,
            )
            .unwrap(),
        );
        let query = CoincidentEdgeQuery {
            start_vertex: a,
            end_vertex: b,
            curve: &composite,
            curve_owner: None,
            interval: Extent1d::from_min_max(0.0, 1.0),
            tolerance: 1e-6,
        };
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            None
        );
    }

    /// #19045 review: a vertex's ball covers the query curve's end only while it stays
    /// clear of its far vertices. A line 0.3 beside the box's unit edge, asked between the
    /// edge's two vertices, would give each a ball of 0.6: together they hold the whole
    /// edge and the whole line, which were then proved one edge though 0.3 apart. The two
    /// balls reach each other (0.6 + 0.6 > 1), so both keep their stored tolerance and the
    /// line is no edge's; the edge's own line still is.
    #[test]
    fn vertex_balls_that_reach_each_other_prove_no_edge() {
        let mut k = Kernel::default();
        let (brep, e, a, b, face) = box_edge(&mut k);
        let beside = Curve::from(crate::curve::line::Line::from_points(
            p(0.0, 0.3, 0.0),
            p(1.0, 0.3, 0.0),
            3,
        ));
        let mut query = CoincidentEdgeQuery {
            start_vertex: a,
            end_vertex: b,
            curve: &beside,
            curve_owner: None,
            interval: Extent1d::from_min_max(0.0, 1.0),
            tolerance: 1e-6,
        };
        let balls = vertex_balls(&k, &brep, &query).unwrap();
        for (ball, v) in balls.iter().zip([a, b]) {
            assert_eq!(ball.1, vertex_tolerance(&brep, v).unwrap());
        }
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            None
        );
        let own = Curve::from(crate::curve::line::Line::from_points(
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            3,
        ));
        query.curve = &own;
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            Some(0)
        );
    }

    /// SolidCraft #32553: when an edge on a planar face has `stored_edge_tol > brep.tolerance()`
    /// and its 3D curve drifted within `stored_edge_tol` off the face's UV boundary, a query
    /// curve lying along that UV trim (within `tol`) AND inside `query.tolerance + stored_edge_tol`
    /// of the edge's 3D curve matches the edge instead of duplicating the planar UV trim. A query
    /// shifted off the UV trim by `> tol` still returns `None`, as does a query outside the edge's
    /// 3D tolerance tube.
    #[test]
    fn planar_uv_trim_proves_drifted_edge_only_within_both_certificates() {
        use crate::curve::line::Line;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::surface::surface::p2::SurfaceKind;
        use crate::topology::edgeuse::p1 as eu1;

        let mut k = Kernel::default();
        let (mut brep, e, a, b, _) = box_edge(&mut k);
        let bt = brep.tolerance();

        // Pick a planar face incident to `e` and attach explicit 2D UV trims on all of `e`'s
        // edgeuses belonging to `face` so the test does not depend on edgeuse order.
        let all_eus = crate::topology::edge::edgeuses(&brep, e, None, None).unwrap();
        let face = all_eus
            .iter()
            .copied()
            .find_map(|eu| {
                let f = eu1::face(&brep, eu).unwrap()?;
                matches!(
                    crate::topology::face::p2::surface(&brep, f)
                        .unwrap()
                        .map(Surface::kind),
                    Some(SurfaceKind::Plane(_))
                )
                .then_some(f)
            })
            .unwrap();
        let face_eus: Vec<_> = all_eus
            .into_iter()
            .filter(|&eu| eu1::face(&brep, eu).unwrap() == Some(face))
            .collect();
        let plane = match crate::topology::face::p2::surface(&brep, face)
            .unwrap()
            .unwrap()
            .kind()
        {
            SurfaceKind::Plane(pl) => pl.clone(),
            _ => unreachable!(),
        };
        let uv0 = plane.project_point_to_uv_domain(p(0.0, 0.0, 0.0));
        let uv1 = plane.project_point_to_uv_domain(p(1.0, 0.0, 0.0));
        let line_uv = Curve::from(
            Line::create_line_segment(
                2,
                p(uv0.x, uv0.y, 0.0),
                p(uv1.x, uv1.y, 0.0),
                Some(&Extent1d::from_min_max(0.0, 1.0)),
            )
            .unwrap(),
        );
        for &eu in &face_eus {
            brep.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(line_uv.clone());
        }

        // Drift `e`'s 3D curve normal to the plane by 2.5 * bt (exceeding the capped 2 * bt
        // threshold) with stored_edge_tol = 3 * bt.
        let n = plane.evaluate_normal();
        let drift = n * (2.5 * bt);
        let drifted = Curve::from(Line::from_points(
            p(0.0, 0.0, 0.0) + drift,
            p(1.0, 0.0, 0.0) + drift,
            3,
        ));
        brep.edge_mut(e).unwrap().curve = Some(drifted);
        brep.edge_mut(e).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        brep.edge_mut(e).unwrap().tolerance = 3.0 * bt;

        // 1. Query on the exact UV trim (Line) and inside query.tol + stored_edge_tol -> matches.
        let on_trim = Curve::from(Line::from_points(p(0.0, 0.0, 0.0), p(1.0, 0.0, 0.0), 3));
        let mut query = CoincidentEdgeQuery {
            start_vertex: a,
            end_vertex: b,
            curve: &on_trim,
            curve_owner: None,
            interval: Extent1d::from_min_max(0.0, 1.0),
            tolerance: bt,
        };
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            Some(0)
        );

        // 2. Query shifted along the plane by 2.5 * bt (> tol = 2 * bt) is inside
        // query.tol + stored_edge_tol (sqrt(2.5^2 + 2.5^2) * bt ≈ 3.54 * bt < 4 * bt) of the
        // 3D curve, but off the UV trim by 2.5 * bt -> must NOT match.
        let in_plane_perp = n.cross(Vec3::new(1.0, 0.0, 0.0));
        let shift = in_plane_perp * (2.5 * bt);
        let off_trim = Curve::from(Line::from_points(
            p(0.0, 0.0, 0.0) + shift,
            p(1.0, 0.0, 0.0) + shift,
            3,
        ));
        query.curve = &off_trim;
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            None
        );

        // 3. Query on the UV trim when `e`'s 3D curve drifted beyond query.tol + stored_edge_tol
        // (5 * bt > 4 * bt) -> must NOT match.
        let far_drift = n * (5.0 * bt);
        brep.edge_mut(e).unwrap().curve = Some(Curve::from(Line::from_points(
            p(0.0, 0.0, 0.0) + far_drift,
            p(1.0, 0.0, 0.0) + far_drift,
            3,
        )));
        query.curve = &on_trim;
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            None
        );

        // 4. Both non-rational and rational 2D BSpline UV trims lift identically onto the plane.
        brep.edge_mut(e).unwrap().curve = Some(Curve::from(Line::from_points(
            p(0.0, 0.0, 0.0) + drift,
            p(1.0, 0.0, 0.0) + drift,
            3,
        )));
        let mid_u = 0.5 * (uv0.x + uv1.x);
        let mid_v = 0.5 * (uv0.y + uv1.y);
        for rational in [false, true] {
            let (cpts, knots) = if rational {
                let w = 2.0;
                (
                    vec![
                        CPoint::new(uv0.x, uv0.y, 0.0, 1.0),
                        CPoint::new(mid_u * w, mid_v * w, 0.0, w),
                        CPoint::new(uv1.x, uv1.y, 0.0, 1.0),
                    ],
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
            } else {
                (
                    vec![
                        CPoint::new(uv0.x, uv0.y, 0.0, NOW),
                        CPoint::new(mid_u, mid_v, 0.0, NOW),
                        CPoint::new(uv1.x, uv1.y, 0.0, NOW),
                    ],
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
            };
            let nurb = NurbCurve::new(cpts, 2, knots).unwrap();
            let bsp_uv = Curve::from(BSplineCurve::from_nurb(nurb, 2, false));
            for &eu in &face_eus {
                brep.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(bsp_uv.clone());
            }
            assert_eq!(
                find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
                Some(0),
                "rational={rational}"
            );
        }

        // 5. When the plane's origin/UV coordinates are so large that the lift's rounding
        // bound reaches or exceeds `tol`, the trim certificate cleanly declines the match.
        let huge_origin =
            plane.evaluate_point_fast(crate::math::Point2::new(0.0, 0.0)) + in_plane_perp * 1.0e12;
        let huge_plane = crate::surface::plane::Plane::from_normal(huge_origin, n);
        let huv0 = huge_plane.project_point_to_uv_domain(p(0.0, 0.0, 0.0));
        let huv1 = huge_plane.project_point_to_uv_domain(p(1.0, 0.0, 0.0));
        let huge_uv = Curve::from(
            Line::create_line_segment(
                2,
                p(huv0.x, huv0.y, 0.0),
                p(huv1.x, huv1.y, 0.0),
                Some(&Extent1d::from_min_max(0.0, 1.0)),
            )
            .unwrap(),
        );
        brep.face_mut(face).unwrap().surface = Some(Surface::from(huge_plane));
        for &eu in &face_eus {
            brep.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(huge_uv.clone());
        }
        assert_eq!(
            find_edge_proved_along(&k, &brep, face, &query, &[e], None).unwrap(),
            None
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
