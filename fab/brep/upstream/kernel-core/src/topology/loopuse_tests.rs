
    use super::*;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;
    use crate::topology::{
        Edge, Edgeuse, Face, Faceuse, Loop, Loopuse, Region, RegionId, Shell, Vertex, Vertexuse,
    };

    fn line(a: Point3, c: Point3) -> Curve {
        let pw = vec![
            CPoint::new(a.x, a.y, a.z, NOW),
            CPoint::new(c.x, c.y, c.z, NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nl, 3, false))
    }

    /// The 3D end of an edge use on its edge curve, read from its orientation.
    fn curve_end(b: &Brep, k: &Kernel, use_: EdgeuseId, start: bool) -> Point3 {
        let u = b.edgeuse(use_).unwrap();
        let e = b.edge(u.edge.unwrap()).unwrap();
        let c = e.curve.as_ref().unwrap();
        let t = if (u.orientation == OrientType::Same) == start {
            e.interval.min()
        } else {
            e.interval.max()
        };
        c.evaluate_point(k, t).unwrap()
    }

    fn eu(i: u32) -> EdgeuseId {
        EdgeuseId::from_index(i)
    }

    fn lu(i: u32) -> LoopuseId {
        LoopuseId::from_index(i)
    }

    /// A lamina unit square on a plane: face uses 0 / 1, loop 0 with loop uses 0
    /// (`SAME` edge uses `2 i`, CCW `0 -> 2 -> 4 -> 6`) and 1 (`OPPOSITE` edge uses
    /// `2 i + 1`), edge `i` a line from corner `i` to corner `i + 1` (corner 2 moved by
    /// `gap` along x on edge 1's end).
    fn square(gap: f64) -> Brep {
        let mut b = Brep::new();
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
            faceuse: Some(FaceuseId::from_index(0)),
            ..Face::new(ShellId::from_index(0))
        })
        .unwrap();
        b.add_loop_record(Loop {
            face: FaceId::from_index(0),
            edges: Vec::new(),
            loopuse: Some(lu(0)),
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
                loopuses: vec![lu(k)],
                sibling_links: None,
            })
            .unwrap();
            b.add_loopuse_record(Loopuse {
                faceuse: Some(FaceuseId::from_index(k)),
                loop_: Some(LoopId::from_index(0)),
                mate: Some(lu(1 - k)),
                start: LoopuseStart::Edgeuse(Some(eu(if k == 0 { 0 } else { 7 }))),
                orientation: OrientType::Same,
            })
            .unwrap();
        }
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let p = |i: usize| {
            let c = corners[i % 4];
            Vec3::new(c[0], c[1], 0.0)
        };
        for i in 0..4u32 {
            b.add_vertex_record(Vertex {
                point: p(i as usize),
                tolerance: 1e-4,
                ..Vertex::default()
            })
            .unwrap();
            let (next, prev) = ((i + 1) % 4, (i + 3) % 4);
            let mut end = p(next as usize);
            if i == 1 {
                end.x += gap;
            }
            b.add_edge_record(Edge {
                vertices: [VertexId::from_index(i), VertexId::from_index(next)],
                edgeuses: vec![eu(2 * i), eu(2 * i + 1)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-4,
                curve: Some(line(p(i as usize), end)),
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(lu(0))),
                ccw: Some(eu(2 * next)),
                cw: Some(eu(2 * prev)),
                vertexuse: Some(VertexuseId::from_index(2 * i)),
                orientation: OrientType::Same,
                ..Edgeuse::default()
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(lu(1))),
                ccw: Some(eu(2 * prev + 1)),
                cw: Some(eu(2 * next + 1)),
                vertexuse: Some(VertexuseId::from_index(2 * i + 1)),
                orientation: OrientType::Opposite,
                ..Edgeuse::default()
            })
            .unwrap();
            for (v, e) in [(i, 2 * i), (next, 2 * i + 1)] {
                b.add_vertexuse_record(Vertexuse {
                    vertex: Some(VertexId::from_index(v)),
                    owner: VertexuseOwner::Edgeuse(Some(eu(e))),
                    ..Vertexuse::default()
                })
                .unwrap();
            }
        }
        b
    }

    #[test]
    fn types() {
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(topo::TYPE));
        assert!(!is_kind_of(LOOP_TYPE));
        assert!(loop_is_kind_of(LOOP_TYPE));
        assert!(!loop_is_kind_of(TYPE));
        assert_eq!(loop_class_type(), 16003);
        assert_eq!(TYPE_STRING, "SmLoopuse_TYPE");
        assert_eq!(LOOP_CLASS_STRING, "SmLoop");
    }

    #[test]
    fn accessors_and_walks() {
        let b = square(0.0);
        assert_eq!(loopuse_type(&b, lu(0)).unwrap(), EDGEUSE_TYPE);
        assert!(is_edge_loopuse(&b, lu(0)).unwrap());
        assert!(!is_vertex_loopuse(&b, lu(0)).unwrap());
        assert_eq!(vertexuse(&b, lu(0)).unwrap(), None);
        assert_eq!(
            eu_or_vu(&b, lu(1)).unwrap(),
            Some(EntityRef::Edgeuse(eu(7)))
        );
        assert_eq!(other_loopuse(&b, lu(0)).unwrap(), Some(lu(1)));
        assert_eq!(shell(&b, lu(1)).unwrap(), Some(ShellId::from_index(0)));
        let ids = |v: Vec<EdgeuseId>| v.into_iter().map(EdgeuseId::index).collect::<Vec<_>>();
        assert_eq!(ids(edgeuses(&b, lu(0), None, None).unwrap()), [0, 2, 4, 6]);
        assert_eq!(ids(edgeuses(&b, lu(1), None, None).unwrap()), [7, 5, 3, 1]);
        let e = edges(&b, lu(1), None).unwrap();
        assert_eq!(e.len(), 4);
        assert_eq!(e.first(), Some(&Some(EdgeId::from_index(3))));
        let v = vertices(&b, lu(0), None).unwrap();
        assert_eq!(
            v,
            (0..4)
                .map(|i| Some(VertexId::from_index(i)))
                .collect::<Vec<_>>()
        );
        assert_eq!(vertexuses(&b, lu(1), None).unwrap().len(), 4);
        // the attribute filter sees the entity of each list
        let only = |e: EntityRef| e == EntityRef::Edge(EdgeId::from_index(2));
        assert_eq!(
            edges(&b, lu(0), Some(&only)).unwrap(),
            [Some(EdgeId::from_index(2))]
        );
        assert!(vertices(&b, lu(0), Some(&only)).unwrap().is_empty());
        // the connection filter
        let c = edgeuses(
            &b,
            lu(0),
            None,
            Some(EntityRef::Edge(EdgeId::from_index(1))),
        )
        .unwrap();
        assert_eq!(ids(c), [2]);
        // loop-level views
        assert_eq!(
            loop_face(&b, LoopId::from_index(0)).unwrap(),
            Some(FaceId::from_index(0))
        );
        assert_eq!(
            loop_loopuses(&b, LoopId::from_index(0)).unwrap(),
            (lu(0), Some(lu(1)))
        );
        assert!(is_outer_loop(&b, LoopId::from_index(0)).unwrap());
        assert_eq!(loop_edgeuses(&b, LoopId::from_index(0)).unwrap().len(), 4);
    }

    #[test]
    fn closure() {
        let k = Kernel::default();
        let b = square(0.0);
        assert!(is_closed_ptrs(&b, lu(0)).unwrap());
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(c.closed);
        assert_eq!(c.max_gap, 0.0);
        assert_eq!(c.edgeuse, None);
        // a gap over tolerance (0.5 > 2e-4) reports open, with the gap (WR-93); the
        // open output is `(gap - tol) + tol`, which need not be bit-exact
        let b = square(0.5);
        let c = is_closed_3d(&k, &b, lu(0), false).unwrap();
        assert!(!c.closed);
        assert_eq!(c.edgeuse, Some(eu(2)));
        assert!((c.max_gap - 0.5).abs() <= 1e-9 * 0.5);
        assert_eq!(c.xsect_tol_3d, 2e-4);
        // a broken CCW chain
        let mut b = square(0.0);
        b.edgeuse_mut(eu(4)).unwrap().ccw = None;
        assert!(!is_closed_ptrs(&b, lu(0)).unwrap());
        assert_eq!(edgeuses(&b, lu(0), None, None).unwrap().len(), 3);
        // a chain cycling without its start
        b.edgeuse_mut(eu(4)).unwrap().ccw = Some(eu(2));
        assert!(matches!(
            is_closed_ptrs(&b, lu(0)),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            edgeuses(&b, lu(0), None, None),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(loop_is_closed_3d(&k, &b, LoopId::from_index(0), true).is_err());
    }

    #[test]
    fn cached_face_props_refresh_after_vertex_tolerance_growth() {
        use crate::heal::face_props::{
            ContainmentType, FaceProps, HealerOpType, LoopProps, PropStage, Tri,
        };
        let k = Kernel::default();
        let face = FaceId::from_index(0);
        let id = LoopId::from_index(0);
        let corner = VertexId::from_index(2);
        let mut b = square(3e-4);
        let mut props = FaceProps::<EntityRef>::for_face(face, 0);
        props.prop_stage = PropStage::Stage3;
        let mut lp = LoopProps::for_loop(id);
        lp.closed_3d = Tri::from(loop_is_closed_3d(&k, &b, id, true).unwrap().unwrap().closed);
        lp.closed_ptrs = Tri::from(loop_is_closed_ptrs(&b, id).unwrap());
        lp.good_closed = Tri::from(lp.closed_3d == lp.closed_ptrs);
        lp.containment = ContainmentType::OuterLoop;
        assert_eq!(lp.closed_3d, Tri::False);
        assert_eq!(lp.closed_ptrs, Tri::True);
        props.loop_props.push(lp);
        props.closed_loop_cnt = 1;
        props.outer_loop_cnt = 1;
        props.bad_closed_3d_loop_cnt = 1;
        props.bad_closed_ptr_loop_cnt = 0;
        props.bad_loop_problems = Tri::True;
        b.vertex_mut(corner).unwrap().tolerance = 2.6e-4;
        assert!(is_closed_3d(&k, &b, lu(0), true).unwrap().closed);
        props
            .set_props_stage3(&k, &b, face, 0, HealerOpType::All)
            .unwrap();
        assert_eq!(props.prop_stage, PropStage::Stage3);
        assert_eq!(props.loop_props[0].closed_3d, Tri::True);
        assert_eq!(props.loop_props[0].good_closed, Tri::True);
        assert_eq!(props.bad_loop_problems, Tri::from(props.has_problems(4)));
        assert_eq!(props.bad_closed_3d_loop_cnt, 0);
        assert_eq!(props.bad_closed_ptr_loop_cnt, 0);
        assert_eq!(props.closed_loop_cnt, 1);
        assert_eq!(props.loop_props[0].containment, ContainmentType::OuterLoop);
    }

    #[test]
    fn local_vertex_zone_closes_only_a_shared_bounded_junction() {
        let k = Kernel::default();
        let corner = VertexId::from_index(2);
        let mut b = square(3e-4);
        assert!(!is_closed_3d(&k, &b, lu(0), true).unwrap().closed);
        b.vertex_mut(corner).unwrap().tolerance = 2.6e-4;
        for side in [lu(0), lu(1)] {
            assert!(is_closed_3d(&k, &b, side, true).unwrap().closed);
        }
        assert_eq!(b.vertex(corner).unwrap().tolerance, 2.6e-4);

        // Identical points with different topology do not supply a shared vertex.
        let duplicate = b
            .add_vertex_record(Vertex {
                point: b.vertex(corner).unwrap().point,
                tolerance: 2.6e-4,
                ..Vertex::default()
            })
            .unwrap();
        let start = VertexuseId::from_index(4);
        b.vertexuse_mut(start).unwrap().vertex = Some(duplicate);
        assert!(!is_closed_3d(&k, &b, lu(0), true).unwrap().closed);
        b.vertexuse_mut(start).unwrap().vertex = Some(corner);

        // Each endpoint must lie within the vertex and its own edge's zones.
        b.vertex_mut(corner).unwrap().point.z += 1e-3;
        assert!(!is_closed_3d(&k, &b, lu(0), true).unwrap().closed);
    }

    #[test]
    fn surface_loop_and_curve_closure_share_bounded_vertex_junctions() {
        let k = Kernel::default();
        let corner = VertexId::from_index(2);
        let gap = 6e-4;
        let mut b = square(gap);
        b.vertex_mut(corner).unwrap().tolerance = 2.6e-4;
        b.vertex_mut(corner).unwrap().point.x += gap * 0.5;
        let surface = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            crate::geom::vector2d::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-2.0, -2.0, 2.0, 2.0),
        ));
        // Keep UV ends tied to the geometric curves, independently of the
        // vertex positions being tested. Without trims the UV ends use vertices.
        for i in 0..8 {
            let trim = b.edge(EdgeId::from_index(i / 2)).unwrap().curve.clone();
            b.edgeuse_mut(eu(i)).unwrap().uv_trim_curve = trim;
        }

        let check = |b: &mut Brep, expected: bool| {
            for side in [lu(0), lu(1)] {
                b.loop_mut(LoopId::from_index(0)).unwrap().loopuse = Some(side);
                let curve = is_closed_3d(&k, b, side, true).unwrap();
                assert_eq!(curve.closed, expected);
                let closure = crate::topology::trimming_tools::check_loop(
                    &k,
                    b,
                    &surface,
                    LoopId::from_index(0),
                    1e-5,
                    None,
                )
                .unwrap();
                assert_eq!(closure, if expected { 0 } else { 3 });
            }
        };
        // Each endpoint is 3e-4 from the vertex (within 1e-4 + 2.6e-4).
        // Their 6e-4 gap needs both vertex radii, beyond max(edge limit, radius).
        check(&mut b, true);
        assert_eq!(b.vertex(corner).unwrap().tolerance, 2.6e-4);

        // The gap still fits the expanded bound, but one endpoint misses its zone.
        b.vertex_mut(corner).unwrap().point.x += 1e-4;
        check(&mut b, false);
        // Both endpoints outside the vertex zone must also be rejected.
        b.vertex_mut(corner).unwrap().point.z += 1e-3;
        check(&mut b, false);
    }

    #[test]
    fn is_closed_3d_reports_open_gaps() {
        // WR-93: upstream's `XSectTol3d - Gap` is negative for an over-tolerance gap,
        // so it never exceeds 0 and the loop is always reported closed.
        let k = Kernel::default();

        // A 0.5 gap over the edges' 2e-4 cross-section tolerance: open on both scans.
        let b = square(0.5);
        let gap = curve_end(&b, &k, eu(2), false).distance(curve_end(&b, &k, eu(4), true));
        for check_all in [false, true] {
            let c = is_closed_3d(&k, &b, lu(0), check_all).unwrap();
            assert!(!c.closed);
            assert_eq!(c.edgeuse, Some(eu(2)));
            assert_eq!(c.xsect_tol_3d, 2e-4);
            // The open output is `(gap - tol) + tol`, which need not be bit-exact.
            assert!((c.max_gap - gap).abs() <= 1e-9 * gap.max(c.max_gap));
        }

        // A gap under the tolerance stays closed (1e-4 < 2e-4).
        let b = square(1e-4);
        let gap = curve_end(&b, &k, eu(2), false).distance(curve_end(&b, &k, eu(4), true));
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(c.closed);
        assert_eq!(c.xsect_tol_3d, 2e-4);
        assert!((c.max_gap - gap).abs() <= 1e-9 * gap.max(c.max_gap));

        // A closed square has no gap.
        let b = square(0.0);
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(c.closed);
        assert_eq!(c.edgeuse, None);
        assert_eq!(c.max_gap, 0.0);

        // A vertex loop use is closed with zero outputs.
        let mut b = square(0.0);
        b.loopuse_mut(lu(0)).unwrap().start =
            LoopuseStart::Vertexuse(Some(VertexuseId::from_index(0)));
        b.vertexuse_mut(VertexuseId::from_index(0)).unwrap().owner =
            VertexuseOwner::Loopuse(Some(lu(0)));
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(c.closed);
        assert_eq!(c.edgeuse, None);
        assert_eq!(c.max_gap, 0.0);
        assert_eq!(c.xsect_tol_3d, 0.0);
    }

    #[test]
    fn is_closed_3d_picks_first_or_largest_exceedance() {
        let k = Kernel::default();

        // Two gaps in CCW order: 0.2 at edge use 2, then 0.5 at edge use 4, both over
        // the 2e-4 cross-section tolerance.
        let mut b = square(0.2);
        b.edge_mut(EdgeId::from_index(2)).unwrap().curve =
            Some(line(Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 1.5, 0.0)));

        // `check_all_gaps == FALSE` stops at the first over-tolerance gap.
        let c = is_closed_3d(&k, &b, lu(0), false).unwrap();
        assert!(!c.closed);
        assert_eq!(c.edgeuse, Some(eu(2)));
        assert_eq!(c.xsect_tol_3d, 2e-4);
        let gap = curve_end(&b, &k, eu(2), false).distance(curve_end(&b, &k, eu(4), true));
        assert!((c.max_gap - gap).abs() <= 1e-9 * gap.max(c.max_gap));

        // `TRUE` keeps the largest tolerance exceedance, the later 0.5 gap.
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(!c.closed);
        assert_eq!(c.edgeuse, Some(eu(4)));
        assert_eq!(c.xsect_tol_3d, 2e-4);
        let gap = curve_end(&b, &k, eu(4), false).distance(curve_end(&b, &k, eu(6), true));
        assert!((c.max_gap - gap).abs() <= 1e-9 * gap.max(c.max_gap));

        // Selection uses the exceedance, not the absolute gap: 0.2 over 0.01 exceeds by
        // 0.19, 0.5 over 0.4 by 0.1, so the earlier, smaller gap is reported.
        b.edge_mut(EdgeId::from_index(1)).unwrap().tolerance = 0.01;
        b.edge_mut(EdgeId::from_index(2)).unwrap().tolerance = 0.0;
        b.edge_mut(EdgeId::from_index(3)).unwrap().tolerance = 0.4;
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(!c.closed);
        assert_eq!(c.edgeuse, Some(eu(2)));
        assert_eq!(c.xsect_tol_3d, 0.01);
        let gap = curve_end(&b, &k, eu(2), false).distance(curve_end(&b, &k, eu(4), true));
        assert!((c.max_gap - gap).abs() <= 1e-9 * gap.max(c.max_gap));

        // Equal exceedances keep the first (strict `>`).
        let mut b = square(0.25);
        b.edge_mut(EdgeId::from_index(2)).unwrap().curve =
            Some(line(Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 1.25, 0.0)));
        let c = is_closed_3d(&k, &b, lu(0), true).unwrap();
        assert!(!c.closed);
        assert_eq!(c.edgeuse, Some(eu(2)));
    }

    #[test]
    fn connectivity() {
        let b = square(0.0);
        let l = LoopId::from_index(0);
        assert!(is_connected_to(&b, lu(0), None).unwrap());
        assert!(is_connected_to(&b, lu(0), Some(EntityRef::Loop(l))).unwrap());
        assert!(is_connected_to(&b, lu(0), Some(EntityRef::Face(FaceId::from_index(0)))).unwrap());
        assert!(!is_connected_to(
            &b,
            lu(0),
            Some(EntityRef::Faceuse(FaceuseId::from_index(1)))
        )
        .unwrap());
        assert!(is_connected_to(&b, lu(0), Some(EntityRef::Edgeuse(eu(2)))).unwrap());
        assert!(!is_connected_to(&b, lu(0), Some(EntityRef::Edgeuse(eu(3)))).unwrap());
        assert!(
            is_connected_to(&b, lu(1), Some(EntityRef::Region(RegionId::from_index(0)))).unwrap()
        );
        assert!(is_connected_to(&b, lu(0), Some(EntityRef::Edge(EdgeId::from_index(0)))).unwrap());
        assert!(loop_is_connected_to(&b, l, Some(EntityRef::Loopuse(lu(1)))).unwrap());
        assert!(
            loop_is_connected_to(&b, l, Some(EntityRef::Shell(ShellId::from_index(0)))).unwrap()
        );
        assert!(
            loop_is_connected_to(&b, l, Some(EntityRef::Faceuse(FaceuseId::from_index(1))))
                .unwrap()
        );
        assert!(
            loop_is_connected_to(&b, l, Some(EntityRef::Vertex(VertexId::from_index(0)))).unwrap()
        );
    }

    #[test]
    fn mutation() {
        let mut b = square(0.0);
        // SetEdgeuse only to an edge use of this loop use
        set_edgeuse(&mut b, lu(0), Some(eu(4))).unwrap();
        assert_eq!(
            eu_or_vu(&b, lu(0)).unwrap(),
            Some(EntityRef::Edgeuse(eu(4)))
        );
        assert!(set_edgeuse(&mut b, lu(0), Some(eu(1)))
            .is_err_and(|e| e.upstream_status() == Some(1001)));
        assert!(set_edgeuse(&mut b, lu(0), None).is_err());
        // CollectEdgeuses re-owns the CCW list
        collect_edgeuses(&mut b, lu(1), Some(eu(0))).unwrap();
        assert_eq!(
            b.edgeuse(eu(6)).unwrap().owner,
            EdgeuseOwner::Loopuse(Some(lu(1)))
        );
        assert!(
            collect_edgeuses(&mut b, lu(1), None).is_err_and(|e| e.upstream_status() == Some(1006))
        );
        set_orientation(&mut b, lu(0), OrientType::Opposite).unwrap();
        assert_eq!(orientation(&b, lu(0)).unwrap(), OrientType::Opposite);
        set_loop(&mut b, lu(0), None).unwrap();
        assert_eq!(loop_(&b, lu(0)).unwrap(), None);
        // flipping a loop on a face runs its post-edit notification through
        // SmFace::GetUpwardEdgeuses (topology.face_p4)
        let mut b = square(0.0);
        flip_loop_orientation(&mut b, LoopId::from_index(0)).unwrap();
        // without the face, the edge use lists swap loop uses
        let mut b = square(0.0);
        b.faceuse_mut(FaceuseId::from_index(0)).unwrap().face = None;
        flip_loop_orientation(&mut b, LoopId::from_index(0)).unwrap();
        assert_eq!(
            eu_or_vu(&b, lu(0)).unwrap(),
            Some(EntityRef::Edgeuse(eu(7)))
        );
        assert_eq!(
            b.edgeuse(eu(0)).unwrap().owner,
            EdgeuseOwner::Loopuse(Some(lu(1)))
        );
        assert_eq!(
            b.edgeuse(eu(1)).unwrap().owner,
            EdgeuseOwner::Loopuse(Some(lu(0)))
        );
    }

    #[test]
    fn issue_521_uv_corners_skip_an_edgeuse_whose_ends_fail() {
        // tangency-labs/smlib 7a35f33 (SmLoop::GetUVCornerBoundaries): an edge use whose
        // trim curve's ends cannot be evaluated adds no boundary; upstream carries the
        // previous edge use's ends on (or unset ones) and classifies those.
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        for bad in [0, 2] {
            let mut b = square(0.0);
            for i in 0..4 {
                b.edgeuse_mut(eu(2 * i)).unwrap().uv_trim_curve =
                    b.edge(EdgeId::from_index(i)).unwrap().curve.clone();
            }
            b.edgeuse_mut(eu(bad)).unwrap().uv_trim_curve = Some(Curve::from(BSplineCurve::new(2)));
            let bad_edge = eu1::edge(&b, eu(bad)).unwrap();
            let k = Kernel::default();
            let on = uv_corner_boundaries(&k, &mut b, LoopId::from_index(0), &dom, 1e-6).unwrap();
            assert!(!on.on_edges.contains(&bad_edge), "bad={bad}: {on:?}");
            assert_eq!(on.on_edges.len(), 6, "bad={bad}: {on:?}");
        }
    }

    #[test]
    fn vertex_loop_and_corners() {
        let k = Kernel::default();
        let mut b = square(0.0);
        // make loop use 0 a vertex loop of vertex use 0, loop use 1 of vertex use 1
        for (l, v) in [(0, 0), (1, 1)] {
            b.loopuse_mut(lu(l)).unwrap().start =
                LoopuseStart::Vertexuse(Some(VertexuseId::from_index(v)));
            b.vertexuse_mut(VertexuseId::from_index(v)).unwrap().owner =
                VertexuseOwner::Loopuse(Some(lu(l)));
        }
        assert_eq!(
            vertexuses(&b, lu(0), None).unwrap(),
            [Some(VertexuseId::from_index(0))]
        );
        assert_eq!(
            vertices(&b, lu(1), None).unwrap(),
            [Some(VertexId::from_index(1))]
        );
        assert!(edgeuses(&b, lu(0), None, None).unwrap().is_empty());
        assert!(is_closed_ptrs(&b, lu(0)).unwrap());
        assert!(is_closed_3d(&k, &b, lu(0), true).unwrap().closed);
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let c = uv_corner_boundaries(&k, &mut b, LoopId::from_index(0), &dom, 1e-6).unwrap();
        assert_eq!(c.boundaries, SS_NONE);
        // the plane is closed in neither direction
        assert!(!is_missing_seam_at_vertices(&k, &mut b, lu(0)).unwrap());
        b.faceuse_mut(FaceuseId::from_index(0)).unwrap().face = None;
        flip_loop_orientation(&mut b, LoopId::from_index(0)).unwrap();
        assert_eq!(
            vertexuse(&b, lu(0)).unwrap(),
            Some(VertexuseId::from_index(1))
        );
        assert_eq!(
            b.vertexuse(VertexuseId::from_index(0)).unwrap().owner,
            VertexuseOwner::Loopuse(Some(lu(1)))
        );
    }

    #[test]
    fn quadrants() {
        let o = Vec3::new(1.0, 1.0, 0.0);
        assert_eq!(calc_quad_num(o, Vec3::new(2.0, 2.0, 0.0)), 0);
        assert_eq!(calc_quad_num(o, Vec3::new(0.0, 2.0, 0.0)), 1);
        assert_eq!(calc_quad_num(o, Vec3::new(0.0, 0.0, 0.0)), 2);
        assert_eq!(calc_quad_num(o, Vec3::new(2.0, 0.0, 0.0)), 3);
        assert_eq!(calc_quad_num(o, o), 0);
        assert_eq!(calc_quad_num(o, Vec3::new(1.0, 0.0, 0.0)), 3);
        assert_eq!(calc_quad_num(o, Vec3::new(0.0, 1.0, 0.0)), 1);
    }

    #[test]
    fn requested_trim_prepares_only_the_visited_use_and_bounds_retries() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_pyramid(&mut k, Vec3::ZERO, 5.0, 20.0)
            .unwrap();
        let edgeuse = crate::topology::brep::p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .flat_map(|e| b.edge(e).unwrap().edgeuses.iter().copied())
            .find(|&eu| eu1::uv_trim_curve(&b, eu).unwrap().0.is_none())
            .unwrap();
        let count = |b: &Brep| {
            b.edgeuses()
                .iter()
                .filter(|(_, eu)| eu.uv_trim_curve.is_some())
                .count()
        };
        let before = count(&b);
        let mut preparation = crate::query::brep::RayPreparation::default();
        assert!(QueryTopology::Requested(&b, &preparation)
            .ensure_trim_curve(&k, edgeuse)
            .is_err_and(|e| matches!(e, SolidError::PreparationRequired { .. })));
        assert_eq!(
            preparation.take_request(),
            Some(crate::query::brep::PreparationRequest::UvTrim(edgeuse))
        );
        assert_eq!(count(&b), before);
        preparation
            .prepare(
                &k,
                &mut b,
                crate::query::brep::PreparationRequest::UvTrim(edgeuse),
            )
            .unwrap();
        assert_eq!(count(&b), before + 1);
        assert!(QueryTopology::Requested(&b, &preparation)
            .ensure_trim_curve(&k, edgeuse)
            .unwrap());
        assert_eq!(preparation.take_request(), None);
        assert!(matches!(
            preparation.prepare(
                &k,
                &mut b,
                crate::query::brep::PreparationRequest::UvTrim(edgeuse)
            ),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn prepared_trims_preserve_own_failure_status_and_corner_behavior() {
        let k = Kernel::default();
        let mut b = square(0.0);
        for i in 0..4 {
            let trim = b.edge(EdgeId::from_index(i)).unwrap().curve.clone();
            b.edgeuse_mut(eu(2 * i)).unwrap().uv_trim_curve = trim;
        }
        b.edgeuse_mut(eu(0)).unwrap().drop_curve_fail =
            Some(Box::new(crate::surface::surface::p2::DropCurveFail {
                outcome: crate::surface::surface::p2::DropOutcome::Stopped(
                    crate::error::topology::DropStop::Step(crate::error::SM_ERR),
                ),
                ..crate::surface::surface::p2::DropCurveFail::default()
            }));
        // This use's recorded failure is observed; its mate uses the same trim
        // but must not inherit that failure (GetOrCreateUVTrimCurve semantics).
        for (edgeuse, expected) in [(eu(0), false), (eu(1), true)] {
            let preparation = crate::query::brep::RayPreparation::default();
            assert_eq!(
                QueryTopology::Requested(&b, &preparation)
                    .ensure_trim_curve(&k, edgeuse)
                    .unwrap(),
                expected
            );
            assert_eq!(preparation.take_request(), None);
            assert_eq!(
                QueryTopology::Prepared(&b)
                    .ensure_trim_curve(&k, edgeuse)
                    .unwrap(),
                expected,
            );
            assert_eq!(
                QueryTopology::Mutable((&mut b).into())
                    .ensure_trim_curve(&k, edgeuse)
                    .unwrap(),
                expected,
            );
        }
        // Corner classification ignores the recorded status, unlike containment.
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let prepared = uv_corner_boundaries_with_topology(
            &k,
            &mut QueryTopology::Prepared(&b),
            LoopId::from_index(0),
            &domain,
            1e-6,
        )
        .unwrap();
        assert_ne!(prepared.boundaries, SS_NONE);
        assert_eq!(
            prepared,
            uv_corner_boundaries(&k, &mut b, LoopId::from_index(0), &domain, 1e-6).unwrap(),
        );
    }

    #[test]
    fn collect_edgeuses_skips_unchanged_owner_writes_and_updates_changed_owners() {
        let mut b = square(0.0);
        // Edgeuses 0, 2, 4, 6 already belong to `lu(0)`: re-collecting them must keep
        // owners intact and avoid logging spurious geometry writes.
        b.mark_geometry_writes(1);
        collect_edgeuses(&mut b, lu(0), Some(eu(0))).unwrap();
        let written_unchanged = b.geometry_written(1).unwrap();
        assert!(
            written_unchanged.edgeuses.is_empty(),
            "re-collecting unchanged edgeuse owners must not record edgeuse writes"
        );
        for idx in [0, 2, 4, 6] {
            assert_eq!(
                b.edgeuse(eu(idx)).unwrap().owner,
                EdgeuseOwner::Loopuse(Some(lu(0)))
            );
        }

        // Re-collecting them onto `lu(1)` must update every edgeuse owner.
        b.mark_geometry_writes(2);
        collect_edgeuses(&mut b, lu(1), Some(eu(0))).unwrap();
        let written_changed = b.geometry_written(2).unwrap();
        assert_eq!(written_changed.edgeuses.len(), 4);
        for idx in [0, 2, 4, 6] {
            assert_eq!(
                b.edgeuse(eu(idx)).unwrap().owner,
                EdgeuseOwner::Loopuse(Some(lu(1)))
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
