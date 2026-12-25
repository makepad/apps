
    use super::*;
    use crate::geom::solution_array::SolutionObject;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::{CPoint, NOW, NOZ};
    use crate::surface::plane::Plane;
    use crate::topology::{
        Edge, Edgeuse, Face, Faceuse, Loop, Loopuse, LoopuseStart, Region, Shell, Vertex, Vertexuse,
    };

    /// A lamina square face: two face uses, one loop with two loop uses, four edges
    /// with a `SAME` use in loop use 0 (`a_i`, id `2 i`) and an `OPPOSITE` one in loop
    /// use 1 (`b_i`, id `2 i + 1`).
    fn square() -> Brep {
        let mut b = Brep::new();
        let id = |i: u32| EdgeuseId::from_index(i);
        b.add_region_record(Region {
            in_brep: true,
            ..Region::default()
        })
        .unwrap();
        b.add_shell_record(Shell {
            faces: vec![FaceId::from_index(0)],
            region: Some(RegionId::from_index(0)),
            ..Shell::default()
        })
        .unwrap();
        b.add_face_record(Face {
            loops: vec![LoopId::from_index(0)],
            surface: Some(Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z))),
            ..Face::new(ShellId::from_index(0))
        })
        .unwrap();
        b.add_loop_record(Loop {
            face: FaceId::from_index(0),
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(0)),
        })
        .unwrap();
        for (k, o) in [OrientType::Same, OrientType::Opposite]
            .into_iter()
            .enumerate()
        {
            let k = k as u32;
            b.add_faceuse_record(Faceuse {
                shell: Some(ShellId::from_index(0)),
                face: Some(FaceId::from_index(0)),
                mate: Some(FaceuseId::from_index(1 - k)),
                orientation: o,
                loopuses: vec![LoopuseId::from_index(k)],
                sibling_links: None,
            })
            .unwrap();
            b.add_loopuse_record(Loopuse {
                faceuse: Some(FaceuseId::from_index(k)),
                loop_: Some(LoopId::from_index(0)),
                mate: Some(LoopuseId::from_index(1 - k)),
                start: LoopuseStart::Edgeuse(Some(id(if k == 0 { 0 } else { 7 }))),
                ..Loopuse::default()
            })
            .unwrap();
        }
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for (i, c) in corners.iter().enumerate() {
            b.add_vertex_record(Vertex {
                point: Vec3::new(c[0], c[1], 0.0),
                tolerance: ZONE_TOL_3D,
                ..Vertex::default()
            })
            .unwrap();
            let i = i as u32;
            let (next, prev) = ((i + 1) % 4, (i + 3) % 4);
            b.add_edge_record(Edge {
                vertices: [VertexId::from_index(i), VertexId::from_index(next)],
                edgeuses: vec![id(2 * i), id(2 * i + 1)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-4,
                curve: None,
            })
            .unwrap();
            // a_i runs from vertex i, b_i from vertex i + 1
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ccw: Some(id(2 * next)),
                cw: Some(id(2 * prev)),
                vertexuse: Some(VertexuseId::from_index(2 * i)),
                orientation: OrientType::Same,
                ..Edgeuse::default()
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(1))),
                ccw: Some(id(2 * prev + 1)),
                cw: Some(id(2 * next + 1)),
                vertexuse: Some(VertexuseId::from_index(2 * i + 1)),
                orientation: OrientType::Opposite,
                ..Edgeuse::default()
            })
            .unwrap();
            for (v, e) in [(i, 2 * i), (next, 2 * i + 1)] {
                b.add_vertexuse_record(Vertexuse {
                    vertex: Some(VertexId::from_index(v)),
                    owner: VertexuseOwner::Edgeuse(Some(id(e))),
                    ..Vertexuse::default()
                })
                .unwrap();
            }
        }
        b
    }

    fn uv_line(a: [f64; 2], c: [f64; 2]) -> Curve {
        let pw = vec![
            CPoint::new(a[0], a[1], NOZ, NOW),
            CPoint::new(c[0], c[1], NOZ, NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(
            nl, 2, false,
        ))
    }

    #[test]
    fn type_system() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(topo::TYPE));
        assert!(!is_kind_of(FACEUSE_TYPE));
        assert!(faceuse_is_kind_of(FACEUSE_TYPE));
        assert!(faceuse_is_kind_of(OWNING_TOPOLOGY_TYPE));
        assert!(!faceuse_is_kind_of(TYPE));
        assert_eq!((TYPE_STRING, CLASS_STRING), ("SmEdgeuse_TYPE", "SmEdgeuse"));
    }

    #[test]
    fn mates_radials_and_loop_neighbours() {
        let b = square();
        let a0 = EdgeuseId::from_index(0);
        let b0 = EdgeuseId::from_index(1);
        assert_eq!(mate(&b, a0).unwrap(), Some(b0));
        assert_eq!(mate(&b, b0).unwrap(), Some(a0));
        assert_eq!(radial(&b, a0).unwrap(), Some(b0));
        assert!(!is_strut(&b, a0).unwrap());
        assert_eq!(edgeuse_next(&b, a0).unwrap(), Some(b0));
        assert_eq!(edgeuse_last(&b, a0).unwrap(), Some(b0));
        assert_eq!(faceuse(&b, b0).unwrap(), Some(FaceuseId::from_index(1)));
        assert_eq!(face(&b, a0).unwrap(), Some(FaceId::from_index(0)));
        assert_eq!(shell(&b, a0).unwrap(), Some(ShellId::from_index(0)));
        assert!(brep(&b, a0).unwrap().is_some());
        assert!((tolerance(&b, a0).unwrap() - 1e-4).abs() < 1e-18);
        // a_0 starts at vertex 0: CW neighbour; its mate starts at vertex 1: CCW one
        let v = |i| Some(VertexId::from_index(i));
        assert_eq!(
            corner_mate_edgeuse(&b, a0, v(0)).unwrap(),
            Some(EdgeuseId::from_index(6))
        );
        assert_eq!(
            corner_mate_edgeuse(&b, a0, v(1)).unwrap(),
            Some(EdgeuseId::from_index(2))
        );
        assert_eq!(corner_mate_edgeuse(&b, a0, v(2)).unwrap(), None);
        assert!(edge_is_lamina(&b, EdgeId::from_index(0)).unwrap());
        let lu0: Vec<u32> = loopuse_edgeuses(&b, LoopuseId::from_index(0))
            .unwrap()
            .iter()
            .map(|x| x.index())
            .collect();
        assert_eq!(lu0, vec![0, 2, 4, 6]);
    }

    #[test]
    fn connectivity() {
        let b = square();
        let a1 = EdgeuseId::from_index(2);
        let yes = |t| is_connected_to(&b, a1, Some(t)).unwrap();
        assert!(is_connected_to(&b, a1, None).unwrap());
        assert!(yes(EntityRef::Edge(EdgeId::from_index(1))));
        assert!(!yes(EntityRef::Edge(EdgeId::from_index(0))));
        assert!(yes(EntityRef::Vertex(VertexId::from_index(1))));
        assert!(yes(EntityRef::Vertexuse(VertexuseId::from_index(2))));
        assert!(!yes(EntityRef::Vertexuse(VertexuseId::from_index(3))));
        assert!(yes(EntityRef::Loop(LoopId::from_index(0))));
        assert!(yes(EntityRef::Loopuse(LoopuseId::from_index(0))));
        assert!(!yes(EntityRef::Loopuse(LoopuseId::from_index(1))));
        assert!(yes(EntityRef::Faceuse(FaceuseId::from_index(0))));
        assert!(yes(EntityRef::Region(RegionId::from_index(0))));
        assert!(yes(EntityRef::Brep(crate::topology::BrepId::from_index(0))));
    }

    #[test]
    fn faceuse_collections() {
        let mut b = square();
        let f0 = FaceuseId::from_index(0);
        assert_eq!(
            faceuse_region(&b, f0).unwrap(),
            Some(RegionId::from_index(0))
        );
        assert_eq!(faceuse_loopuses(&b, f0, true, None).unwrap().len(), 1);
        let l = [LoopId::from_index(0)];
        assert_eq!(
            faceuse_loopuses(&b, FaceuseId::from_index(1), true, Some(&l)).unwrap(),
            vec![LoopuseId::from_index(1)]
        );
        assert_eq!(faceuse_edgeuses(&b, f0, false, None).unwrap().len(), 4);
        assert_eq!(
            faceuse_neighbors(&b, f0, false).unwrap(),
            vec![FaceuseId::from_index(1)]
        );
        assert!(faceuse_neighbors(&b, f0, true).unwrap().is_empty());
        let mut out = vec![FaceuseId::from_index(1)];
        faceuse_collect_adjacent(&Kernel::default(), &mut b, f0, &mut out, None).unwrap();
        assert_eq!(out, vec![FaceuseId::from_index(1)]);
    }

    #[test]
    fn uv_trim_curves_live_on_the_same_member() {
        use crate::error::topology::DropStop;
        use crate::surface::surface::p2::DropOutcome;
        let mut b = square();
        let a0 = EdgeuseId::from_index(0);
        let b0 = EdgeuseId::from_index(1);
        // through the OPPOSITE member: lands on its SAME mate
        let step = |status| DropOutcome::Stopped(DropStop::Step(status));
        let mut fail = DropCurveFail::<ObjectHandle> {
            outcome: step(7),
            ..DropCurveFail::default()
        };
        b.vertexuse_mut(VertexuseId::from_index(0))
            .unwrap()
            .vertex_face_gap
            .vertexuse = Some(VertexuseId::from_index(0));
        let old = set_uv_trim_curve(
            &mut b,
            b0,
            UvTrimCurveArg::New(Box::new(uv_line([0.0, 0.0], [1.0, 0.0]))),
            1e-5,
            false,
            Some(&mut fail),
        )
        .unwrap();
        assert!(old.is_none());
        assert!(uv_trim_curve_pointer(&b, a0).unwrap().is_some());
        assert!(uv_trim_curve_pointer(&b, b0).unwrap().is_none());
        let (c, owner) = uv_trim_curve(&b, b0).unwrap();
        assert!(c.is_some());
        assert_eq!(owner, Some(a0));
        assert_eq!(
            drop_curve_fail(&b, b0).unwrap().0.map(|f| f.outcome),
            Some(step(7))
        );
        assert!(!b
            .vertexuse(VertexuseId::from_index(0))
            .unwrap()
            .vertex_face_gap
            .is_init());

        // the attached curve again: only the drop record is updated (and its B-rep set)
        fail.outcome = step(9);
        set_uv_trim_curve(
            &mut b,
            a0,
            UvTrimCurveArg::Current,
            0.0,
            false,
            Some(&mut fail),
        )
        .unwrap();
        assert!(fail.brep.is_some());
        assert_eq!(
            drop_curve_fail(&b, a0).unwrap().0.map(|f| f.outcome),
            Some(step(9))
        );

        // a replaced curve is handed back unless deleted
        let old = set_uv_trim_curve(
            &mut b,
            a0,
            UvTrimCurveArg::New(Box::new(uv_line([0.0, 1.0], [1.0, 1.0]))),
            0.0,
            false,
            None,
        )
        .unwrap();
        assert!(old.is_some());
        assert!(drop_curve_fail(&b, a0).unwrap().0.is_none());

        // growing the edge tolerance grows the vertex tolerances: SmVertex::SetTolerance
        set_uv_trim_curve(
            &mut b,
            a0,
            UvTrimCurveArg::New(Box::new(uv_line([0.0, 1.0], [1.0, 1.0]))),
            1.0,
            true,
            None,
        )
        .unwrap();
        let e = edge(&b, a0).unwrap().unwrap();
        assert_eq!(b.edge(e).unwrap().tolerance, 2.0);
        b.set_validate_only(true);
        set_uv_trim_curve(
            &mut b,
            a0,
            UvTrimCurveArg::New(Box::new(uv_line([0.0, 1.0], [1.0, 1.0]))),
            1.0,
            true,
            None,
        )
        .unwrap();

        delete_uv_trim_curve(&mut b, b0).unwrap();
        assert!(uv_trim_curve(&b, a0).unwrap().0.is_none());

        let (old, _) =
            set_member_uv_trim_curve(&mut b, b0, uv_line([0.0, 0.0], [1.0, 0.0]), None).unwrap();
        assert!(old.is_none());
        assert!(uv_trim_curve_pointer(&b, a0).unwrap().is_some());

        // the SAME member owns the curve it is given, whichever use of the pair placed
        // it (SmEdgeuse::SetMemberUVTrimCurve's pUVTrimCurve->SetOwner(pOwner))
        b.set_naming(crate::topology::NamingScheme::Notify);
        let mut stale = uv_line([0.0, 1.0], [1.0, 1.0]);
        let _ = stale.set_owner(Some(owner_ref_in(&b, b0)), None);
        set_member_uv_trim_curve(&mut b, b0, stale, None).unwrap();
        let owner = uv_trim_curve_pointer(&b, a0)
            .unwrap()
            .and_then(Curve::owner);
        assert_eq!(owner, Some(owner_ref_in(&b, a0)));
        assert!(owner.is_some());
    }

    #[test]
    fn issue_521_loop_gap_is_big_without_trim_and_edge_evaluations() {
        // tangency-labs/smlib 666242b (SmEdgeuse::GetStartPointUVLoopGap): a gap that
        // cannot be measured is SM_BIG_DOUBLE, no closure; upstream measures it from
        // unset points.
        use crate::nurbs::b_spline_curve::BSplineCurve;
        let k = Kernel::default();
        let a0 = EdgeuseId::from_index(0);
        for bad in [0, 6] {
            let mut b = square();
            b.edgeuse_mut(a0).unwrap().uv_trim_curve = Some(uv_line([0.0, 0.0], [1.0, 0.0]));
            b.edgeuse_mut(EdgeuseId::from_index(6))
                .unwrap()
                .uv_trim_curve = Some(uv_line([0.0, 1.0], [0.0, 0.0]));
            b.edgeuse_mut(EdgeuseId::from_index(bad))
                .unwrap()
                .uv_trim_curve = Some(Curve::from(BSplineCurve::new(2)));
            assert_eq!(start_point_uv_loop_gap(&k, &b, a0).unwrap(), BIG_DOUBLE);
        }
        for bad in [0, 3] {
            let mut b = square();
            for (edge, a, z) in [(0, Vec3::ZERO, Vec3::X), (3, Vec3::Y, Vec3::ZERO)] {
                b.edge_mut(EdgeId::from_index(edge)).unwrap().curve =
                    Some(Curve::from(crate::curve::line::Line::from_points(a, z, 3)));
            }
            assert_eq!(start_point_uv_loop_gap(&k, &b, a0).unwrap(), 0.0);
            b.edge_mut(EdgeId::from_index(bad)).unwrap().curve =
                Some(Curve::from(BSplineCurve::new(3)));
            assert_eq!(start_point_uv_loop_gap(&k, &b, a0).unwrap(), BIG_DOUBLE);
        }
    }

    #[test]
    fn start_point_uv_loop_gap_uses_trim_curves() {
        let mut b = square();
        for (i, (s, e)) in [
            ([0.0, 0.0], [1.0, 0.0]),
            ([1.0, 0.0], [1.0, 1.0]),
            ([1.0, 1.0], [0.0, 1.0]),
            ([0.0, 1.0], [0.0, 0.25]),
        ]
        .into_iter()
        .enumerate()
        {
            b.edgeuse_mut(EdgeuseId::from_index(2 * i as u32))
                .unwrap()
                .uv_trim_curve = Some(uv_line(s, e));
        }
        let a0 = EdgeuseId::from_index(0);
        assert!(
            (start_point_uv_loop_gap(&Kernel::default(), &b, a0).unwrap() - 0.25).abs() < 1e-15
        );
        assert_eq!(
            start_point_uv_loop_gap(&Kernel::default(), &b, EdgeuseId::from_index(2)).unwrap(),
            0.0
        );
        // without trim curves the end points are dropped onto the surface
        b.edgeuse_mut(a0).unwrap().uv_trim_curve = None;
        b.edge_mut(EdgeId::from_index(0)).unwrap().curve = None;
        assert!(start_point_uv_loop_gap(&Kernel::default(), &b, a0).is_err());
    }

    #[test]
    fn gaps_of_loop_edge_uses() {
        let k = Kernel::default();
        let mut b = square();
        let a0 = EdgeuseId::from_index(0);
        b.edgeuse_mut(a0)
            .unwrap()
            .max_edge_face_gap
            .set_edgeuse(Some(a0));
        // the square's edges have no curves
        assert!(matches!(
            max_edge_face_gap(&k, &mut b, a0, true),
            Err(SolidError::InvalidInput { .. })
        ));
        // the caches were reset before
        assert!(!is_max_edge_face_gap_init(&b, a0).unwrap());
        assert!(
            calc_edge_ccw_edge_gap(&Kernel::default(), &mut b, a0, false, false)
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            calc_edge_ccw_edge_gap(&Kernel::default(), &mut b, a0, true, false),
            Err(SolidError::InvalidInput { .. })
        ));
        // With curves, both edge/edge and edge/face gaps are evaluated.
        for i in 0..4u32 {
            let e = EdgeId::from_index(i);
            let [v0, v1] = b.edge(e).unwrap().vertices;
            let (p0, p1) = (b.vertex(v0).unwrap().point, b.vertex(v1).unwrap().point);
            let mut line = Curve::from(crate::curve::line::Line::from_points(p0, p1, 3));
            line.set_owner(None, None);
            b.edge_mut(e).unwrap().curve = Some(line);
        }
        let g = calc_edge_ccw_edge_gap(&Kernel::default(), &mut b, a0, true, true)
            .unwrap()
            .unwrap();
        assert!(g.is_init() && g.gap_3d.abs() < 1e-12);
        assert_eq!(b.edgeuse(a0).unwrap().edge_ccw_edge_gap, g);
        let face_gap = max_edge_face_gap(&k, &mut b, a0, true).unwrap().unwrap();
        assert_eq!(face_gap.gap_3d, 0.0);
        assert_eq!(face_gap.edgeuse, Some(a0));
        assert!(is_max_edge_face_gap_init(&b, a0).unwrap());
        // a degenerate edge interval fails before the gap function
        b.edge_mut(EdgeId::from_index(0)).unwrap().interval = Extent1d::from_value(0.5);
        assert!(calc_max_edge_face_gap(&k, &mut b, a0, true)
            .is_err_and(|e| e.upstream_status().is_some()));
    }

    #[test]
    fn missing_links_are_errors() {
        let mut b = square();
        let a0 = EdgeuseId::from_index(0);
        b.edge_mut(EdgeId::from_index(0)).unwrap().edgeuses.clear();
        assert!(matches!(mate(&b, a0), Err(SolidError::InvalidInput { .. })));
        assert!(matches!(
            edgeuse_next(&b, EdgeuseId::from_index(99)),
            Err(SolidError::NotFound { .. })
        ));
        b.edgeuse_mut(a0).unwrap().edge = None;
        assert!(matches!(brep(&b, a0), Err(SolidError::InvalidInput { .. })));
        assert_eq!(tolerance(&b, a0).unwrap(), ZONE_TOL_3D);
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(ObjectKind);
    impl SolutionObject for H {
        fn kind(&self) -> ObjectKind {
            self.0
        }
    }

    #[test]
    fn issue_521_dist_and_dev_is_none_without_surface_derivatives() {
        // tangency-labs/smlib 666242b (sm_CalcDistAndDev): no distance without the
        // derivatives (rDist stays -1); upstream measures from unset ones.
        let k = Kernel::default();
        let s = Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::default());
        let mut sol = Solution::<H>::new();
        sol.objects[0] = Some(H(ObjectKind::Surface));
        sol.start.solution_value = 0.5;
        assert!(
            evaluate_1st_derivatives(&k, &s, Point2::new(0.0, 0.0), Side::Left, Side::Left)
                .is_err()
        );
        assert_eq!(
            calc_dist_and_dev(&k, Vec3::Z, &sol, |_| Some(&s), true).unwrap(),
            (-1.0, Some(-1.0))
        );
        assert_eq!(
            calc_dist_and_dev(&k, Vec3::Z, &sol, |_| Some(&s), false).unwrap(),
            (0.5, None)
        );
    }

    #[test]
    fn dist_and_dev_on_a_plane() {
        let k = &Kernel::default();
        let s = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let mut sol = Solution::<H>::new();
        sol.start.solution_value = 0.5;
        let pt = Vec3::new(3.0, 4.0, 2.0);
        assert_eq!(
            calc_dist_and_dev(k, pt, &sol, |_| Some(&s), false).unwrap(),
            (0.5, None)
        );
        assert_eq!(
            calc_dist_and_dev(k, pt, &sol, |_| Some(&s), true).unwrap(),
            (-1.0, Some(-1.0))
        );
        sol.objects[0] = Some(H(ObjectKind::Surface));
        let (d, dev) = calc_dist_and_dev(k, pt, &sol, |_| Some(&s), true).unwrap();
        assert!((d - 2.0).abs() < 1e-12);
        assert!(dev.is_some_and(|x| x > 0.0));
    }

    #[test]
    fn seam_curves() {
        let a = uv_line([0.0, 0.0], [0.0, 1.0]);
        let c = uv_line([1.0, 0.0], [1.0, 1.0]);
        let d = Extent1d::from_min_max(0.0, 1.0);
        assert!(!are_seam_curves(&[&a], &d, true));
        assert!(are_seam_curves(&[&a, &c], &d, true));
        assert!(are_seam_curves(
            &[&a, &c],
            &Extent1d::from_min_max(0.005, 1.005),
            false
        ));
        assert!(!are_seam_curves(
            &[&a, &c],
            &Extent1d::from_min_max(0.0, 0.5),
            false
        ));
    }

    #[test]
    fn step_off_equations() {
        let k = &Kernel::default();
        let s = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
        let mut e = FindStepOff::new(k, 1.0, Vec3::ZERO, Vec3::Y, &s);
        let mut f = [0.0; 2];
        let mut m = Matrix::new(2, 2);
        let found = e.evaluate(&[0.0, 0.0], &mut f, Some(&mut m)).unwrap();
        assert!(!found);
        let p = s.evaluate_point(k, Point2::new(0.0, 0.0)).unwrap();
        assert!((f[0] - (p.dot(p) - 1.0)).abs() < 1e-12);
        assert!((f[1] - p.y).abs() < 1e-12);
        assert!(e.evaluate(&[0.0], &mut f, None).is_err());
        let mut small = Matrix::new(1, 1);
        assert!(e.evaluate(&[0.0, 0.0], &mut f, Some(&mut small)).is_err());
    }

    #[test]
    fn mate_and_radial_match_reference_across_wire_lamina_manifold_and_errors() {
        let reference = |b: &Brep, eu: EdgeuseId, is_mate: bool| -> Result<Option<EdgeuseId>> {
            let rec = b.edgeuse(eu)?;
            let is_shell = matches!(rec.owner, EdgeuseOwner::Shell(_));
            let Some(e) = rec.edge else {
                return if is_shell {
                    Ok(None)
                } else {
                    Err(null("no edge"))
                };
            };
            let list = b.edge(e)?.edgeuses.as_slice();
            let Some(&prim) = list.first() else {
                return if is_shell {
                    Ok(None)
                } else {
                    Err(null("no primary"))
                };
            };
            let forward = if is_shell {
                true
            } else {
                let same_as_prim = b.edgeuse(prim)?.orientation == rec.orientation;
                if is_mate {
                    same_as_prim
                } else {
                    !same_as_prim
                }
            };
            let Some(i) = list.iter().position(|&x| x == eu) else {
                return Ok(None);
            };
            let n = list.len();
            let next_i = if forward {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            };
            Ok(Some(list[next_i]))
        };

        // 1. Lamina (2 uses), manifold (4 uses), and non-manifold (6 uses) with both primary orientations.
        for n_uses in [2usize, 4, 6] {
            for prim_orient in [OrientType::Same, OrientType::Opposite] {
                let mut b = Brep::new();
                let v0 = b.add_vertex(Vec3::ZERO).unwrap();
                let v1 = b.add_vertex(Vec3::X).unwrap();
                let e = b
                    .add_edge_record(Edge {
                        vertices: [v0, v1],
                        edgeuses: Vec::new(),
                        interval: Extent1d::from_min_max(0.0, 1.0),
                        tolerance: 1e-4,
                        curve: None,
                    })
                    .unwrap();
                let mut uses = Vec::new();
                for idx in 0..n_uses {
                    let orient = if idx % 2 == 0 {
                        prim_orient
                    } else if prim_orient == OrientType::Same {
                        OrientType::Opposite
                    } else {
                        OrientType::Same
                    };
                    let eu = b
                        .add_edgeuse_record(Edgeuse {
                            edge: Some(e),
                            owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                            orientation: orient,
                            ..Edgeuse::default()
                        })
                        .unwrap();
                    uses.push(eu);
                }
                b.edge_mut(e).unwrap().edgeuses = uses.clone();
                for &eu in &uses {
                    assert_eq!(
                        mate(&b, eu).unwrap(),
                        reference(&b, eu, true).unwrap(),
                        "mate n={n_uses} prim={prim_orient:?} eu={eu:?}"
                    );
                    assert_eq!(
                        radial(&b, eu).unwrap(),
                        reference(&b, eu, false).unwrap(),
                        "radial n={n_uses} prim={prim_orient:?} eu={eu:?}"
                    );
                }
                // Detached non-wire eu pointing at `e` but not in `e.edgeuses` returns Ok(None).
                let detached = b
                    .add_edgeuse_record(Edgeuse {
                        edge: Some(e),
                        owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                        orientation: OrientType::Same,
                        ..Edgeuse::default()
                    })
                    .unwrap();
                assert_eq!(mate(&b, detached).unwrap(), None);
                assert_eq!(radial(&b, detached).unwrap(), None);
            }
        }

        // 2. Wire edge uses (Shell owner): both mate and radial step forward, and missing edge/primary returns Ok(None).
        let mut b = Brep::new();
        let v0 = b.add_vertex(Vec3::ZERO).unwrap();
        let v1 = b.add_vertex(Vec3::X).unwrap();
        let e = b
            .add_edge_record(Edge {
                vertices: [v0, v1],
                edgeuses: Vec::new(),
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-4,
                curve: None,
            })
            .unwrap();
        let w0 = b
            .add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Shell(Some(ShellId::from_index(0))),
                orientation: OrientType::Same,
                ..Edgeuse::default()
            })
            .unwrap();
        let w1 = b
            .add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Shell(Some(ShellId::from_index(0))),
                orientation: OrientType::Opposite,
                ..Edgeuse::default()
            })
            .unwrap();
        b.edge_mut(e).unwrap().edgeuses = vec![w0, w1];
        assert_eq!(mate(&b, w0).unwrap(), Some(w1));
        assert_eq!(radial(&b, w0).unwrap(), Some(w1));
        assert_eq!(mate(&b, w1).unwrap(), Some(w0));
        assert_eq!(radial(&b, w1).unwrap(), Some(w0));

        b.edge_mut(e).unwrap().edgeuses.clear();
        assert_eq!(mate(&b, w0).unwrap(), None);
        assert_eq!(radial(&b, w0).unwrap(), None);

        b.edgeuse_mut(w0).unwrap().edge = None;
        assert_eq!(mate(&b, w0).unwrap(), None);
        assert_eq!(radial(&b, w0).unwrap(), None);

        // 3. Non-wire missing edge / missing primary errors + dangling NotFound.
        let bad_loop_eu = b
            .add_edgeuse_record(Edgeuse {
                edge: None,
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                orientation: OrientType::Same,
                ..Edgeuse::default()
            })
            .unwrap();
        assert!(matches!(
            mate(&b, bad_loop_eu),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            radial(&b, bad_loop_eu),
            Err(SolidError::InvalidInput { .. })
        ));
        b.edgeuse_mut(bad_loop_eu).unwrap().edge = Some(e);
        assert!(matches!(
            mate(&b, bad_loop_eu),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            radial(&b, bad_loop_eu),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            radial(&b, EdgeuseId::from_index(999)),
            Err(SolidError::NotFound { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
