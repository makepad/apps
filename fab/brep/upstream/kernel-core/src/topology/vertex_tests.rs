
    use super::*;
    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::tol::ZONE_TOL_3D;
    use crate::math::det;
    use crate::topology::{Edge, Edgeuse, EdgeuseOwner, Region, Shell, Vertex, Vertexuse};

    /// A chain of wire edges v0 - v1 - v2 along `dirs`, each from a vertex to the next,
    /// with optional line curves; plus a shell vertex v3.
    fn chain(curves: bool, d1: Vec3, d2: Vec3) -> (Brep, [VertexId; 4], [EdgeId; 2]) {
        let mut b = Brep::new();
        let r = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let s = b
            .add_shell_record(Shell {
                faces: Vec::new(),
                region: Some(r),
                ..Shell::default()
            })
            .unwrap();
        let p = [Vec3::ZERO, d1, d1 + d2, Vec3::new(5.0, 5.0, 5.0)];
        let v: Vec<VertexId> = p
            .iter()
            .map(|&point| {
                b.add_vertex_record(Vertex {
                    point,
                    tolerance: ZONE_TOL_3D,
                    ..Vertex::default()
                })
                .unwrap()
            })
            .collect();
        // edge i: edge uses 2i (same, at v_i) and 2i+1 (opposite, at v_{i+1})
        let mut es = Vec::new();
        for i in 0..2u32 {
            let curve = curves.then(|| {
                let a = p[i as usize];
                let line = Line::from_points(a, p[i as usize + 1], 3);
                Curve::from(line)
            });
            let e = b
                .add_edge_record(Edge {
                    vertices: [v[i as usize], v[i as usize + 1]],
                    edgeuses: vec![
                        EdgeuseId::from_index(2 * i),
                        EdgeuseId::from_index(2 * i + 1),
                    ],
                    interval: Extent1d::from_min_max(0.0, 1.0),
                    tolerance: ZONE_TOL_3D,
                    curve,
                })
                .unwrap();
            es.push(e);
        }
        for i in 0..4u32 {
            let e = EdgeId::from_index(i / 2);
            b.add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Shell(Some(s)),
                vertexuse: Some(VertexuseId::from_index(i)),
                orientation: if i % 2 == 0 {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                },
                ..Edgeuse::default()
            })
            .unwrap();
        }
        // vertex uses 0..4 of the edge uses, 4 the shell vertex use of v3
        let vu_vertex = [v[0], v[1], v[1], v[2]];
        for (i, &vx) in vu_vertex.iter().enumerate() {
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(vx),
                    owner: VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(i as u32))),
                    ..Vertexuse::default()
                })
                .unwrap();
            b.vertex_mut(vx).unwrap().vertexuses.push(vu);
        }
        let svu = b
            .add_vertexuse_record(Vertexuse {
                vertex: Some(v[3]),
                owner: VertexuseOwner::Shell(Some(s)),
                ..Vertexuse::default()
            })
            .unwrap();
        b.vertex_mut(v[3]).unwrap().vertexuses.push(svu);
        (b, [v[0], v[1], v[2], v[3]], [es[0], es[1]])
    }

    #[test]
    fn types_and_simple_access() {
        assert_eq!(TYPE, 16021);
        assert!(is_kind_of(TYPE));
        assert!(is_kind_of(owning_topology::TYPE));
        assert!(is_kind_of(topo::TYPE));
        assert!(!is_kind_of(vertexuse::TYPE));
        let d = Vertex::default();
        assert_eq!((d.point, d.tolerance), (Vec3::ZERO, 0.0));

        let (mut b, v, _) = chain(false, Vec3::X, Vec3::X);
        assert_eq!(point(&b, v[1]).unwrap(), Vec3::X);
        set_tolerance(&mut b, v[1], 1e-6, true, true).unwrap();
        assert_eq!(tolerance(&b, v[1]).unwrap(), ZONE_TOL_3D);
        set_tolerance(&mut b, v[1], 1e-6, false, true).unwrap();
        assert_eq!(tolerance(&b, v[1]).unwrap(), 1e-6);
        set_tolerance(&mut b, v[1], 1e-3, true, false).unwrap();
        assert_eq!(tolerance(&b, v[1]).unwrap(), 1e-3);
        set_exact(&mut b, v[1], false).unwrap();
        assert!(is_exact(&b, v[1]).unwrap());
        set_poly_vertex(&mut b, v[1], Some(PolyVertexId::from_index(3))).unwrap();
        assert_eq!(
            poly_vertex(&b, v[1]).unwrap(),
            Some(PolyVertexId::from_index(3))
        );
        assert_eq!(
            primary_vertexuse(&b, v[1]).unwrap(),
            Some(VertexuseId::from_index(1))
        );
        assert!(brep(&b, v[1]).unwrap().is_some());
        refresh_tolerance(&mut b, v[1], false).unwrap();
        // no faces: only the edge SetTolerance (topology.edge) runs
        refresh_tolerance(&mut b, v[1], true).unwrap();
    }

    #[test]
    fn adjacency() {
        let (b, v, e) = chain(false, Vec3::X, Vec3::Y);
        assert_eq!(edges(&b, v[1], None).unwrap(), vec![e[0], e[1]]);
        assert_eq!(edges(&b, v[0], None).unwrap(), vec![e[0]]);
        assert_eq!(
            common_edges(&b, v[0], Some(v[1]), None).unwrap(),
            vec![e[0]]
        );
        assert!(common_edges(&b, v[0], Some(v[2]), None).unwrap().is_empty());
        assert!(faces(&b, v[1]).unwrap().is_empty());
        assert_eq!(faceuses(&b, v[1]).unwrap(), vec![None, None]);
        assert!(faceuses(&b, v[3]).unwrap().is_empty());
        assert_eq!(shells(&b, v[1]).unwrap(), vec![ShellId::from_index(0)]);
        assert_eq!(regions(&b, v[1]).unwrap(), vec![RegionId::from_index(0)]);
        assert_eq!(
            shell_in_region(&b, v[1], Some(RegionId::from_index(0))).unwrap(),
            Some(ShellId::from_index(0))
        );
        assert_eq!(shell_in_region(&b, v[1], None).unwrap(), None);
        assert_eq!(edge_start_vertex(&b, e[1]).unwrap(), Some(v[1]));
        assert_eq!(
            edge_vertex_pair(&b, e[1]).unwrap(),
            (Some(v[1]), Some(v[2]))
        );
        assert_eq!(
            edge_vertices(&b, e[0]).unwrap(),
            vec![Some(v[0]), Some(v[1])]
        );
        assert_eq!(
            vertexuses_of_edge(&b, v[1], Some(e[1]), None).unwrap(),
            vec![VertexuseId::from_index(2)]
        );
        assert!(vertexuses_of_edge(&b, v[1], None, None).unwrap().is_empty());
        assert!(
            vertexuses_of_face(&b, v[1], Some(FaceId::from_index(0)), None)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            vertexuse_of_face(&b, v[1], Some(FaceId::from_index(0))).unwrap(),
            None
        );
        assert!(is_wire_vertex(&b, v[1]).unwrap());
        assert!(!is_lamina_vertex(&b, v[1]).unwrap());
        assert!(is_shell_vertex(&b, v[3]).unwrap());
        assert!(!is_shell_vertex(&b, v[1]).unwrap());
        assert!(!is_loop_vertex(&b, v[1]).unwrap());

        let c = |t| is_connected_to(&b, v[1], t).unwrap();
        assert!(c(None));
        assert!(c(Some(EntityRef::Vertex(v[1]))));
        assert!(!c(Some(EntityRef::Vertex(v[0]))));
        assert!(c(Some(EntityRef::Edge(e[0]))));
        assert!(c(Some(EntityRef::Edgeuse(EdgeuseId::from_index(1)))));
        assert!(!c(Some(EntityRef::Edgeuse(EdgeuseId::from_index(0)))));
        assert!(c(Some(EntityRef::Vertexuse(VertexuseId::from_index(2)))));
        assert!(c(Some(EntityRef::Shell(ShellId::from_index(0)))));
        assert!(c(Some(EntityRef::Region(RegionId::from_index(0)))));
        assert!(!c(Some(EntityRef::Faceuse(FaceuseId::from_index(0)))));
    }

    #[test]
    fn tangency_and_topological_vertices() {
        let k = Kernel::default();
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::X);
        assert!(are_edges_tangent(&k, &b, v[1], e[0], e[1], 0.5).unwrap());
        assert!(is_topological_vertex(&k, &mut b, v[1]).unwrap());
        assert!(!is_topological_vertex(&k, &mut b, v[0]).unwrap());

        // a cusp (the second line doubles back) is not topological (WR-92)
        let (mut b, v, _) = chain(true, Vec3::X, -Vec3::X);
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());

        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        assert!(!are_edges_tangent(&k, &b, v[1], e[0], e[1], 0.5).unwrap());
        assert!(are_edges_tangent(&k, &b, v[1], e[0], e[1], 91.0).unwrap());
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());

        // no curves: the same (null) curve; the parameters differ (1 and 0), then match
        let (mut b, v, e) = chain(false, Vec3::X, Vec3::Y);
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());
        b.edge_mut(e[1]).unwrap().interval = Extent1d::from_min_max(1.0, 2.0);
        assert!(is_topological_vertex(&k, &mut b, v[1]).unwrap());
        assert!(matches!(
            are_edges_tangent(&k, &b, v[1], e[0], e[1], 0.5),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// WR-256: a composite curve cannot be evaluated (`SmCompositeCurve` keeps
    /// `SmCurve::Evaluate`, which returns `SM_ERR`), so `GetEndTangent` fails at the end
    /// of edge 0 and the tangent stays the `SmVector3d` default; `AngleBetween` of that
    /// zero-length vector reports `0` in `AreEdgesTangent`. `IsTopologicalVertex` does
    /// not take that angle as G1 evidence (tangency-labs/smlib 7a35f33, WR-663): the
    /// vertex is kept.
    #[test]
    fn failed_end_tangent_reads_the_default_vector() {
        use crate::curve::composite_curve::CompositeCurve;
        let k = Kernel::default();
        // edge 0 ends at v1 on [-1, 0], edge 1 (a line) starts there at 0
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let e0 = b.edge_mut(e[0]).unwrap();
        e0.curve = Some(Curve::from(CompositeCurve::new(3)));
        e0.interval = Extent1d::from_min_max(-1.0, 0.0);
        assert!(edge_end_tangent(&k, &b, e[0], false).is_err());

        // angle 0: tangent for any positive tolerance, not for 0
        assert!(are_edges_tangent(&k, &b, v[1], e[0], e[1], 0.5).unwrap());
        assert!(are_edges_tangent(&k, &b, v[1], e[1], e[0], 0.5).unwrap());
        assert!(!are_edges_tangent(&k, &b, v[1], e[0], e[1], 0.0).unwrap());
        // the parameters agree (0 and 0), but the failed tangent gives no angle: the
        // curves are not shown to meet G1 and the vertex is kept (fork 7a35f33)
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());
    }

    // tangency-labs/smlib 7a35f33 (SmVertex::IsTopologicalVertex): without the angle
    // between the two tangents (the default zero tangent of a failed end evaluation)
    // the curves are not shown to meet G1, so the vertex is kept.
    #[test]
    fn issue_2009_vertex_without_tangent_angle_is_kept() {
        use crate::curve::composite_curve::CompositeCurve;
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let e0 = b.edge_mut(e[0]).unwrap();
        e0.curve = Some(Curve::from(CompositeCurve::new(3)));
        e0.interval = Extent1d::from_min_max(-1.0, 0.0);
        let k = Kernel::default();
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());
    }

    #[test]
    fn gaps_and_notify() {
        let k = Kernel::default();
        let (mut b, v, _) = chain(false, Vec3::X, Vec3::X);
        // no curves, no faces: no gaps
        assert_eq!(max_gap_3d(&k, &mut b, v[1], None, None).unwrap(), None);
        // cached edge gaps on both uses of v1
        for (i, g) in [(1u32, 0.5), (2, 0.25)] {
            let vu = VertexuseId::from_index(i);
            let r = b.vertexuse_mut(vu).unwrap();
            r.vertex_edge_gap.vertexuse = Some(vu);
            r.vertex_edge_gap.gap_3d = g;
        }
        for i in 0..2 {
            b.edge_mut(EdgeId::from_index(i)).unwrap().curve =
                Some(Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3)));
        }
        let mut list = vec![HeldGap {
            holder: VertexuseId::from_index(0),
            gap: VertexGap::Edge(VertexEdgeGap::new()),
        }];
        let m = max_up_dim_gap_3d(&k, &mut b, v[1], Some(&mut list), Some(0.3)).unwrap();
        assert_eq!(
            m.map(|g| (g.holder.index(), g.gap.length())),
            Some((1, 0.5))
        );
        assert_eq!(list.len(), 1);
        assert!(matches!(
            max_up_dim_gap_3d(&k, &mut b, v[1], None, None),
            Err(SolidError::InvalidInput { .. })
        ));

        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let r = |key: u64| ObjectRef {
            type_code: TYPE,
            key: ObjectKey(key),
        };
        records.insert(ObjectKey(1), Topology::new());
        let vu_ref = |vu: VertexuseId| ObjectRef {
            type_code: vertexuse::TYPE,
            key: ObjectKey(100 + u64::from(vu.index())),
        };
        set_point(
            &mut b,
            v[1],
            Vec3::new(1.0, 1.0, 0.0),
            &mut records,
            &mut attrs,
            None,
            r(1),
            &vu_ref,
        )
        .unwrap();
        assert_eq!(point(&b, v[1]).unwrap(), Vec3::new(1.0, 1.0, 0.0));
        assert!(!b
            .vertexuse(VertexuseId::from_index(1))
            .unwrap()
            .vertex_edge_gap
            .is_init());
        assert!(!b
            .vertexuse(VertexuseId::from_index(2))
            .unwrap()
            .vertex_edge_gap
            .is_init());
    }

    #[test]
    fn wr92_rejects_cusps_and_keeps_smooth_g1_and_corners() {
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };

        let k = Kernel::default();

        let dir_deg = |deg: f64| -> Vec3 {
            let rad = deg * (PI / 180.0);
            Vec3::new(det::cos(rad), det::sin(rad), 0.0)
        };

        // Line-chain cases: (d2, expected)
        for (d2, want) in [
            (Vec3::X, true),          // 0.0° smooth G1 continuation
            (dir_deg(0.3), true),     // 0.3° within SM_CONTINUITY_ANGLE (0.5°)
            (dir_deg(0.6), false),    // 0.6° outside SM_CONTINUITY_ANGLE
            (Vec3::Y, false),         // 90.0° right-angle corner
            (-Vec3::X, false),        // 180.0° exact cusp
            (dir_deg(179.7), false),  // 179.7° near-cusp within 0.5° of PI
            (dir_deg(-179.7), false), // -179.7° near-cusp within 0.5° of -PI
        ] {
            let (mut b, v, e) = chain(true, Vec3::X, d2);
            assert_eq!(is_topological_vertex(&k, &mut b, v[1]).unwrap(), want);
            assert_eq!(
                are_edges_tangent(&k, &b, v[1], e[0], e[1], CONTINUITY_ANGLE).unwrap(),
                want
            );
        }

        // Curved degree-2 B-splines (not lines) meeting at matching parameter 1.0
        let quad = |pts: [Point3; 3], u0: f64, u1: f64| -> Curve {
            Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 2,
                    control_points: &pts,
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &[3, 3],
                    knots: &[u0, u1],
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            )
        };

        let c0 = quad(
            [
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            ],
            0.0,
            1.0,
        );
        assert!(c0
            .is_line(&k, IS_LINE_SAMPLES, ZONE_TOL_3D / 1000.0)
            .unwrap()
            .is_none());

        for (pts1, want) in [
            // Smooth G1 continuation at (1, 0, 0) with outgoing tangent +X
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(1.5, 0.0, 0.0),
                    Vec3::new(2.0, 1.0, 0.0),
                ],
                true,
            ),
            // 180° curved cusp at (1, 0, 0) with outgoing tangent -X
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.5, 0.0, 0.0),
                    Vec3::new(0.0, -1.0, 0.0),
                ],
                false,
            ),
            // 90° curved corner at (1, 0, 0) with outgoing tangent +Y
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(1.0, 0.5, 0.0),
                    Vec3::new(2.0, 1.0, 0.0),
                ],
                false,
            ),
        ] {
            let c1 = quad(pts1, 1.0, 2.0);
            assert!(c1
                .is_line(&k, IS_LINE_SAMPLES, ZONE_TOL_3D / 1000.0)
                .unwrap()
                .is_none());
            let (mut b, v, e) = chain(false, Vec3::X, pts1[2] - Vec3::X);
            let e0 = b.edge_mut(e[0]).unwrap();
            e0.curve = Some(c0.clone());
            e0.interval = Extent1d::from_min_max(0.0, 1.0);
            let e1 = b.edge_mut(e[1]).unwrap();
            e1.curve = Some(c1);
            e1.interval = Extent1d::from_min_max(1.0, 2.0);

            assert_eq!(is_topological_vertex(&k, &mut b, v[1]).unwrap(), want);
        }
    }

    /// #30988: two curved edges meeting at different parameters of their curves (the second
    /// curve held on [5, 6], not [1, 2]): not topological upstream; between curves, the smooth
    /// continuation is and the cusp and the corner still are not. A line and a curve likewise,
    /// either first.
    #[test]
    fn between_curves_the_parameters_may_differ_but_not_the_tangents() {
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };

        let k = Kernel::default();
        let quad = |pts: [Point3; 3], u0: f64, u1: f64| -> Curve {
            Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 2,
                    control_points: &pts,
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &[3, 3],
                    knots: &[u0, u1],
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            )
        };
        let c0 = quad(
            [
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            ],
            0.0,
            1.0,
        );
        for (pts1, want) in [
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(1.5, 0.0, 0.0),
                    Vec3::new(2.0, 1.0, 0.0),
                ],
                true,
            ),
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.5, 0.0, 0.0),
                    Vec3::new(0.0, -1.0, 0.0),
                ],
                false,
            ),
            (
                [
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(1.0, 0.5, 0.0),
                    Vec3::new(2.0, 1.0, 0.0),
                ],
                false,
            ),
        ] {
            let (mut b, v, e) = chain(false, Vec3::X, pts1[2] - Vec3::X);
            let e0 = b.edge_mut(e[0]).unwrap();
            e0.curve = Some(c0.clone());
            e0.interval = Extent1d::from_min_max(0.0, 1.0);
            let e1 = b.edge_mut(e[1]).unwrap();
            e1.curve = Some(quad(pts1, 5.0, 6.0));
            e1.interval = Extent1d::from_min_max(5.0, 6.0);
            assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());
            assert_eq!(
                is_topological_vertex_between_curves(&k, &mut b, v[1]).unwrap(),
                want
            );
        }

        // a line and a curve held apart, both ways round: turning within the vertex test's
        // angle (0.3 of 0.5 degrees) they pass, past it (0.6) not
        let dir_deg = |deg: f64| {
            let rad = deg * (PI / 180.0);
            Vec3::new(det::cos(rad), det::sin(rad), 0.0)
        };
        for (deg, want) in [(0.3, true), (0.6, false), (-0.3, true), (-0.6, false)] {
            let t = dir_deg(deg);
            let (mut b, v, e) = chain(true, Vec3::X, Vec3::X);
            let e1 = b.edge_mut(e[1]).unwrap();
            e1.curve = Some(quad(
                [Vec3::X, Vec3::X + t * 0.5, Vec3::new(2.0, 1.0, 0.0)],
                5.0,
                6.0,
            ));
            e1.interval = Extent1d::from_min_max(5.0, 6.0);
            assert_eq!(
                is_topological_vertex_between_curves(&k, &mut b, v[1]).unwrap(),
                want,
                "a line into a curve at {deg} degrees"
            );
            let (mut b, v, e) = chain(true, Vec3::X, Vec3::X);
            let e0 = b.edge_mut(e[0]).unwrap();
            e0.curve = Some(quad(
                [Vec3::new(0.0, 1.0, 0.0), Vec3::X - t * 0.5, Vec3::X],
                5.0,
                6.0,
            ));
            e0.interval = Extent1d::from_min_max(5.0, 6.0);
            assert_eq!(
                is_topological_vertex_between_curves(&k, &mut b, v[1]).unwrap(),
                want,
                "a curve into a line at {deg} degrees"
            );
        }
    }

    #[test]
    fn wr92_reversed_and_inside_out_edges_distinguish_g1_from_cusp() {
        use crate::curve::line::BoundedLineOptions;
        use crate::nurbs::b_spline_curve::{
            BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
        };

        let k = Kernel::default();

        // 1a. Reversed second line edge (at_start1 == false, at_start2 == false):
        // smooth G1 continuation (0,0,0) -> (1,0,0) -> (2,0,0) with opposing raw tangents
        let (mut b, v, e) = chain(false, Vec3::X, Vec3::X);
        b.edge_mut(e[0]).unwrap().curve =
            Some(Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3)));
        b.edge_mut(e[1]).unwrap().vertices = [v[2], v[1]];
        b.edge_mut(e[1]).unwrap().curve = Some(Curve::from(Line::from_points(
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::X,
            3,
        )));
        b.edgeuse_mut(EdgeuseId::from_index(2)).unwrap().orientation = OrientType::Opposite;
        b.edgeuse_mut(EdgeuseId::from_index(3)).unwrap().orientation = OrientType::Same;
        assert_eq!(edge_start_vertex(&b, e[1]).unwrap(), Some(v[2]));
        assert!(are_edges_tangent(&k, &b, v[1], e[0], e[1], CONTINUITY_ANGLE).unwrap());
        assert!(is_topological_vertex(&k, &mut b, v[1]).unwrap());

        // 1b. Reversed second line edge forming a 180° cusp (0,0,0) -> (1,0,0) and
        // (1,0,0) -> (0,0,0) whose raw curve tangents are parallel (+X and +X)
        let (mut b, v, e) = chain(false, Vec3::X, -Vec3::X);
        b.edge_mut(e[0]).unwrap().curve =
            Some(Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3)));
        b.edge_mut(e[1]).unwrap().vertices = [v[2], v[1]];
        b.edge_mut(e[1]).unwrap().curve =
            Some(Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3)));
        b.edgeuse_mut(EdgeuseId::from_index(2)).unwrap().orientation = OrientType::Opposite;
        b.edgeuse_mut(EdgeuseId::from_index(3)).unwrap().orientation = OrientType::Same;
        assert_eq!(edge_start_vertex(&b, e[1]).unwrap(), Some(v[2]));
        assert!(!are_edges_tangent(&k, &b, v[1], e[0], e[1], CONTINUITY_ANGLE).unwrap());
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());

        // 1c. Same reversed-edge check on curved degree-2 B-splines meeting at param 1.0
        let quad = |pts: [Point3; 3]| -> Curve {
            Curve::from(
                BSplineCurve::create_canonical(&CanonicalData {
                    dim: 3,
                    degree: 2,
                    control_points: &pts,
                    form: BSplineCurveForm::Unspecified,
                    knot_multiplicities: &[3, 3],
                    knots: &[0.0, 1.0],
                    knot_type: KnotType::Unspecified,
                    weights: None,
                    trim: None,
                })
                .unwrap(),
            )
        };
        for (pts1, want) in [
            (
                [
                    Vec3::new(2.0, 1.0, 0.0),
                    Vec3::new(1.5, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                ],
                true,
            ),
            (
                [
                    Vec3::new(0.0, -1.0, 0.0),
                    Vec3::new(0.5, 0.0, 0.0),
                    Vec3::new(1.0, 0.0, 0.0),
                ],
                false,
            ),
        ] {
            let (mut b, v, e) = chain(false, Vec3::X, pts1[0] - Vec3::X);
            b.edge_mut(e[0]).unwrap().curve = Some(quad([
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.5, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            ]));
            b.edge_mut(e[1]).unwrap().vertices = [v[2], v[1]];
            b.edge_mut(e[1]).unwrap().curve = Some(quad(pts1));
            b.edgeuse_mut(EdgeuseId::from_index(2)).unwrap().orientation = OrientType::Opposite;
            b.edgeuse_mut(EdgeuseId::from_index(3)).unwrap().orientation = OrientType::Same;
            assert_eq!(is_topological_vertex(&k, &mut b, v[1]).unwrap(), want);
        }

        // 2. Line::bounded with inside_out = true (IsLine returns STEP vector, while NURB
        // parameter runs opposite to STEP)
        let domain = Extent1d::from_min_max(0.0, 1.0);
        let opts = BoundedLineOptions {
            inside_out: true,
            ..BoundedLineOptions::default()
        };

        // Smooth G1 continuation: NURB [0, 1] runs from (1,0,0) to (2,0,0)
        let line_io_smooth = Line::bounded(Vec3::new(2.0, 0.0, 0.0), -Vec3::X, &domain, &opts);
        assert!(line_io_smooth.evaluate_point(0.0).approx_eq(Vec3::X));
        assert!(line_io_smooth
            .evaluate_point(1.0)
            .approx_eq(Vec3::new(2.0, 0.0, 0.0)));
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::X);
        b.edge_mut(e[1]).unwrap().curve = Some(Curve::from(line_io_smooth));
        assert!(are_edges_tangent(&k, &b, v[1], e[0], e[1], CONTINUITY_ANGLE).unwrap());
        assert!(is_topological_vertex(&k, &mut b, v[1]).unwrap());

        // 180° cusp: NURB [0, 1] runs from (1,0,0) back to (0,0,0)
        let line_io_cusp = Line::bounded(Vec3::ZERO, Vec3::X, &domain, &opts);
        assert!(line_io_cusp.evaluate_point(0.0).approx_eq(Vec3::X));
        assert!(line_io_cusp.evaluate_point(1.0).approx_eq(Vec3::ZERO));
        let (mut b, v, e) = chain(true, Vec3::X, -Vec3::X);
        b.edge_mut(e[1]).unwrap().curve = Some(Curve::from(line_io_cusp));
        assert!(!are_edges_tangent(&k, &b, v[1], e[0], e[1], CONTINUITY_ANGLE).unwrap());
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());
    }

    #[test]
    fn wr92_propagates_failed_start_tangent_evaluation() {
        use crate::curve::composite_curve::CompositeCurve;
        use crate::error::SM_ERR;

        let k = Kernel::default();

        // 1. Edge 1 starts at v[1] (at_start2 == true) at matching parameter 1.0, and
        // CompositeCurve::evaluate returns SM_ERR.
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let e1 = b.edge_mut(e[1]).unwrap();
        e1.curve = Some(Curve::from(CompositeCurve::new(3)));
        e1.interval = Extent1d::from_min_max(1.0, 2.0);
        assert!(edge_end_tangent(&k, &b, e[1], true).is_err());
        assert!(matches!(
            is_topological_vertex(&k, &mut b, v[1]),
            Err(e) if crate::error::upstream_status(&e) == Some(SM_ERR)
        ));

        // The callers: `GetTopologicalVertices` and the boolean cleanup return the error;
        // `RemoveTopologicalEdgesAndVertices` ignores it and keeps the vertex.
        let mut k_mut = Kernel::default();
        assert!(matches!(
            crate::topology::brep::p1::topological_vertices(&k, &mut b),
            Err(e) if crate::error::upstream_status(&e) == Some(SM_ERR)
        ));
        // the cleanup visits an intersection vertex with a mate
        let mut relations = crate::boolean::merge::p1::CleanupRelations {
            vertices: vec![v[1]],
            ..Default::default()
        };
        relations.mates.vertices.record(v[1], v[3]).unwrap();
        assert!(matches!(
            crate::boolean::merge::p1::boolean_post_process(&mut k_mut, &mut b, &relations, false),
            Err(e) if crate::error::upstream_status(&e) == Some(SM_ERR)
        ));
        crate::topology::brep::p5::remove_topological_edges_and_vertices(
            &mut k_mut, &mut b, None, None,
        )
        .unwrap();
        assert!(b.vertex_list().contains(&v[1]));

        // 2. Edge 0 reversed so it starts at v[1] (at_start1 == true) at matching
        // parameter 0.0, and CompositeCurve::evaluate returns SM_ERR.
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        b.edge_mut(e[0]).unwrap().vertices = [v[1], v[0]];
        b.edge_mut(e[0]).unwrap().curve = Some(Curve::from(CompositeCurve::new(3)));
        b.edge_mut(e[0]).unwrap().interval = Extent1d::from_min_max(0.0, 1.0);
        b.edgeuse_mut(EdgeuseId::from_index(0)).unwrap().orientation = OrientType::Opposite;
        b.edgeuse_mut(EdgeuseId::from_index(1)).unwrap().orientation = OrientType::Same;
        assert_eq!(edge_start_vertex(&b, e[0]).unwrap(), Some(v[1]));
        assert!(edge_end_tangent(&k, &b, e[0], true).is_err());
        assert!(matches!(
            is_topological_vertex(&k, &mut b, v[1]),
            Err(e) if crate::error::upstream_status(&e) == Some(SM_ERR)
        ));

        // 3. When GetEndTangent(false) fails (WR-256): -Vec3::UNDEF still fails
        // AngleBetween and keeps the vertex (WR-663).
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let e0 = b.edge_mut(e[0]).unwrap();
        e0.curve = Some(Curve::from(CompositeCurve::new(3)));
        e0.interval = Extent1d::from_min_max(-1.0, 0.0);
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());
    }

    /// #30924: a vertex incident to two closed loops (e.g. a figure-eight tangent pinch) or
    /// one closed loop and one open edge holds 3 or 4 edge ends even though `vertex::edges`
    /// deduplicates to 2 distinct edges. `is_topological_vertex` must return `false`, and
    /// `delete_topological_vertex` must refuse with `TopologyFailure::ClosedEdge` without
    /// mutating either edge's curve or interval.
    #[test]
    fn vertex_on_closed_edges_is_not_topological_and_join_leaves_edges_intact() {
        use crate::error::topology::TopologyFailure;
        use crate::error::Reason;
        use crate::primitive::api_curves::create_circle;
        use crate::topology::brep::p5::delete_topological_vertex;

        let mut k = Kernel::default();
        // Start from a 2-edge chain at v[1] = (1, 0, 0) and turn both edges into closed circles
        // meeting tangentially at v[1] with opposite start tangents (+Y and -Y) at parameter 0.
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::X);
        let c1 = create_circle(Point3::new(-4.0, 0.0, 0.0), 5.0).unwrap();
        let mut c2 = create_circle(Point3::new(-3.0, 0.0, 0.0), 4.0).unwrap();
        let c2_ivl = c2.natural_interval();
        c2.reverse_parameterization(&c2_ivl).unwrap();

        for (&edge_id, curve) in e.iter().zip([c1, c2]) {
            let ivl = curve.natural_interval();
            let rec = b.edge_mut(edge_id).unwrap();
            rec.vertices = [v[1], v[1]];
            rec.curve = Some(Curve::from(curve));
            rec.interval = ivl;
        }
        // Move the outer vertexuses (0 on v[0], 3 on v[2]) onto v[1] so both edges close on v[1].
        for (old_v, vu_idx) in [(v[0], 0u32), (v[2], 3u32)] {
            let vu = VertexuseId::from_index(vu_idx);
            b.vertex_mut(old_v).unwrap().vertexuses.retain(|&u| u != vu);
            b.vertexuse_mut(vu).unwrap().vertex = Some(v[1]);
            b.vertex_mut(v[1]).unwrap().vertexuses.push(vu);
        }

        assert_eq!(edges(&b, v[1], None).unwrap(), vec![e[0], e[1]]);
        assert!(crate::topology::edge::is_closed(&b, e[0]).unwrap());
        assert!(crate::topology::edge::is_closed(&b, e[1]).unwrap());
        assert!(!is_topological_vertex(&k, &mut b, v[1]).unwrap());

        let mid_of = |k: &Kernel, b: &Brep, id: EdgeId| {
            let rec = b.edge(id).unwrap();
            rec.curve
                .as_ref()
                .unwrap()
                .evaluate_point(k, rec.interval.evaluate(0.5))
                .unwrap()
        };
        let before_e0 = mid_of(&k, &b, e[0]);
        let before_e1 = mid_of(&k, &b, e[1]);
        let err = delete_topological_vertex(&mut k, &mut b, true, Some(v[1]), None).unwrap_err();
        assert!(
            matches!(
                err,
                SolidError::Failed(ref f)
                    if matches!(f.reason, Reason::Topology(TopologyFailure::ClosedEdge))
            ),
            "expected TopologyFailure::ClosedEdge, got {err:?}"
        );
        // Neither edge's curve was mutated before refusal.
        assert!(mid_of(&k, &b, e[0]).distance(before_e0) < 1e-12);
        assert!(mid_of(&k, &b, e[1]).distance(before_e1) < 1e-12);
    }

    /// #21340: the chain's middle vertex v1 moved `off` from its edges' common end at
    /// `(1, 0, 0)`, with tolerance `tol`; edge 0 optionally an offset of its line (a curve
    /// kind with no bound on its evaluation's error) at `offset` in the plane of normal z.
    fn merged(tol: f64, off: Vec3, offset: Option<f64>) -> (Kernel, Brep, VertexId) {
        let (mut b, v, e) = chain(true, Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
        if let Some(d) = offset {
            let rec = b.edge_mut(e[0]).unwrap();
            let line = rec.curve.take().unwrap();
            let c = crate::curve::offset_curve::OffsetCurve::new(
                3,
                line,
                Extent1d::from_min_max(0.0, 1.0),
                Vec3::new(0.0, 0.0, 1.0),
                d,
                true,
            )
            .unwrap();
            let c = Curve::from(c);
            assert!(c.point_error_bound(1.0).is_none());
            rec.curve = Some(c);
        }
        let vr = b.vertex_mut(v[1]).unwrap();
        vr.point += off;
        vr.tolerance = tol;
        (Kernel::default(), b, v[1])
    }

    /// The farthest end of `v`'s edges at it: (distance, whether every end is within half
    /// `v`'s tolerance).
    fn farthest(k: &Kernel, b: &Brep, v: VertexId) -> (f64, bool) {
        let at = b.vertex(v).unwrap().point;
        let tol = b.vertex(v).unwrap().tolerance;
        let mut far = 0.0_f64;
        for x in edges(b, v, None).unwrap() {
            let rec = b.edge(x).unwrap();
            let (s0, s1) = crate::topology::edge::start_end_vertices(b, x).unwrap();
            for (end, t) in [(s0, rec.interval.min()), (s1, rec.interval.max())] {
                if end == Some(v) {
                    let p = rec.curve.as_ref().unwrap().evaluate_point(k, t).unwrap();
                    far = far.max(at.distance(p));
                }
            }
        }
        (far, far <= 0.5 * tol)
    }

    #[test]
    fn issue_21340_merged_vertex_covers_ends_inside_its_ball() {
        // both line ends 0.3 from v1, inside the ball of radius 0.5: v1 grows to twice the
        // certified reach, just above 0.6, and covers both ends
        let (k, mut b, v) = merged(0.5, Vec3::new(0.0, 0.3, 0.0), None);
        assert!(!farthest(&k, &b, v).1);
        let reach = edge_end_reach(&k, &b, v).unwrap();
        assert!((0.3..=0.3 * (1.0 + 1e-12)).contains(&reach), "{reach}");
        cover_merged_ends(&k, &mut b, v).unwrap();
        assert_eq!(
            b.vertex(v).unwrap().tolerance.to_bits(),
            (2.0 * reach).to_bits()
        );
        let (far, covered) = farthest(&k, &b, v);
        assert!(covered && (far - 0.3).abs() < 1e-15, "{far}");

        // already larger than twice the reach: grow-only, unchanged
        let (k, mut b, v) = merged(0.7, Vec3::new(0.0, 0.3, 0.0), None);
        cover_merged_ends(&k, &mut b, v).unwrap();
        assert_eq!(b.vertex(v).unwrap().tolerance, 0.7);
    }

    #[test]
    fn issue_21340_merged_vertex_keeps_its_tolerance_past_its_ball() {
        // the ends 0.3 from v1, outside the ball of radius 0.2 (#21511's `sss_point` case):
        // the reach is not the merge's neighbourhood and v1 stays at 0.2
        let (k, mut b, v) = merged(0.2, Vec3::new(0.0, 0.3, 0.0), None);
        assert!(edge_end_reach(&k, &b, v).unwrap() > 0.2);
        cover_merged_ends(&k, &mut b, v).unwrap();
        assert_eq!(b.vertex(v).unwrap().tolerance, 0.2);
    }

    #[test]
    fn issue_21340_merged_vertex_takes_no_uncertified_end() {
        // edge 0 an offset of its line by 0.1 (no bound on its evaluation's error), its end
        // farther from v1 (moved 0.3 in z: sqrt(0.09 + 0.01)) than edge 1's line end: the
        // reach and the grown tolerance are those with edge 0 left out
        let off = Vec3::new(0.0, 0.0, 0.3);
        let (k, mut b, v) = merged(0.5, off, Some(0.1));
        assert!(farthest(&k, &b, v).0 > 0.31);
        let (_, mut without, w) = merged(0.5, off, None);
        without.edge_mut(EdgeId::from_index(0)).unwrap().curve = None;
        assert_eq!(
            edge_end_reach(&k, &b, v).unwrap().to_bits(),
            edge_end_reach(&k, &without, w).unwrap().to_bits()
        );
        cover_merged_ends(&k, &mut b, v).unwrap();
        cover_merged_ends(&k, &mut without, w).unwrap();
        let tol = b.vertex(v).unwrap().tolerance;
        assert_eq!(
            tol.to_bits(),
            without.vertex(w).unwrap().tolerance.to_bits()
        );
        assert!(tol > 0.6 && tol < 0.62, "{tol}");
    }

    /// #33644: a box's corner vertex 3e-4 off along z, so 3e-4 from its three edges' ends and
    /// from the face square to z: with a tolerance of 5e-4 it grows to twice that distance,
    /// 6e-4, rounded up; at 2e-4 the distance is no rounding, and at 7e-4 it is covered
    /// already, so both stay.
    #[test]
    fn issue_33644_a_vertex_covers_its_own_distance_from_ends_and_faces() {
        for (tol, grows) in [(5e-4, true), (2e-4, false), (7e-4, false)] {
            let mut k = Kernel::default();
            let mut b =
                crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0)
                    .unwrap();
            let v = b.vertex_list()[0];
            let r = b.vertex_mut(v).unwrap();
            r.point += Vec3::new(0.0, 0.0, 3e-4);
            r.tolerance = tol;
            cover_ends_and_faces(&k, &mut b, v).unwrap();
            let now = b.vertex(v).unwrap().tolerance;
            if grows {
                assert!((6e-4..6.000_001e-4).contains(&now), "{tol}: {now}");
            } else {
                assert_eq!(now, tol);
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Ent(EntityRef);

    impl crate::intersect::point_class::ClassObject for Ent {
        fn class_kind(&self) -> crate::intersect::point_class::ClassObjectKind {
            use crate::intersect::point_class::ClassObjectKind as K;
            match self.0 {
                EntityRef::Vertex(_) => K::Vertex,
                EntityRef::Edge(_) => K::Edge,
                _ => K::Other,
            }
        }
    }

    /// Every end of every edge at each of `vs` within half that vertex's tolerance
    /// (`AssertValid`'s edge-end test), with the distances.
    fn ends_on_vertices(k: &Kernel, b: &Brep, vs: &[VertexId]) -> (bool, Vec<f64>) {
        let mut ok = true;
        let mut far = Vec::new();
        for &v in vs {
            let rec = b.vertex(v).unwrap();
            for x in edges(b, v, None).unwrap() {
                let e = b.edge(x).unwrap();
                let (s0, s1) = crate::topology::edge::start_end_vertices(b, x).unwrap();
                for (end, t) in [(s0, e.interval.min()), (s1, e.interval.max())] {
                    if end == Some(v) {
                        let p = e.curve.as_ref().unwrap().evaluate_point(k, t).unwrap();
                        let d = rec.point.distance(p);
                        ok &= d <= 0.5 * rec.tolerance;
                        far.push(d);
                    }
                }
            }
        }
        (ok, far)
    }

    /// #21511: a point merge onto the chain's middle vertex v1 with a surf/surf/surf
    /// point `sss` (the `topology.brep_p9` `point_merge_7_sss_point` rows' shape). Edge 1
    /// is its line, a cubic B-spline over its natural interval, one over an interior
    /// sub-interval (v2 moved onto that curve's point there) or (3) the quarter ellipse
    /// of radii 2 and 1 about the origin from `(2, 0, 0)` to `(0, 1, 0)` over its natural
    /// interval. Also returns v0's and v2's points before the merge.
    fn sss_merge(
        edge1: u8,
        sss: Point3,
    ) -> (Kernel, Brep, [VertexId; 4], [EdgeId; 2], [Point3; 2]) {
        use crate::intersect::point_class::{BrepMerge, PointClassType, PointClassification};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let mut k = Kernel::default();
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        if edge1 == 3 {
            let quarter = Extent1d::from_min_max(0.0, 90.0);
            let frame = crate::geom::axis2_placement::Axis2Placement::default();
            let c = Curve::from(
                crate::curve::ellipse::Ellipse::create_canonical(
                    &k,
                    &frame,
                    2.0,
                    1.0,
                    Some(&quarter),
                    None,
                )
                .unwrap(),
            );
            let iv = c.natural_interval();
            let (p0, p1) = (
                c.evaluate_point(&k, iv.min()).unwrap(),
                c.evaluate_point(&k, iv.max()).unwrap(),
            );
            assert!(p0.distance(Point3::new(2.0, 0.0, 0.0)) < 1e-12, "{p0:?}");
            assert!(p1.distance(Point3::new(0.0, 1.0, 0.0)) < 1e-12, "{p1:?}");
            let rec = b.edge_mut(e[1]).unwrap();
            rec.curve = Some(c);
            rec.interval = iv;
            b.edge_mut(e[0]).unwrap().curve =
                Some(Curve::from(Line::from_points(Vec3::ZERO, p0, 3)));
            b.vertex_mut(v[1]).unwrap().point = p0;
            b.vertex_mut(v[2]).unwrap().point = p1;
        } else if edge1 > 0 {
            let cp = |x: f64, y: f64| CPoint::new(x, y, 0.0, NOW);
            let (pw, knots) = if edge1 == 1 {
                let pw = vec![cp(1.0, 0.0), cp(1.4, 0.3), cp(0.8, 0.7), cp(1.0, 1.0)];
                (pw, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])
            } else {
                let pw = vec![
                    cp(1.0, -0.5),
                    cp(1.3, 0.0),
                    cp(0.7, 0.4),
                    cp(1.2, 0.8),
                    cp(0.9, 1.2),
                    cp(1.0, 1.6),
                ];
                (
                    pw,
                    vec![-1.0, -1.0, -1.0, -1.0, 0.5, 1.5, 2.0, 2.0, 2.0, 2.0],
                )
            };
            let c = Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(pw, 3, knots).unwrap(),
                3,
                false,
            ));
            let (p0, p1) = (
                c.evaluate_point(&k, 0.0).unwrap(),
                c.evaluate_point(&k, 1.0).unwrap(),
            );
            b.edge_mut(e[1]).unwrap().curve = Some(c);
            // edge 0's line ends at edge 1's start (v1), v2 at edge 1's end
            b.edge_mut(e[0]).unwrap().curve =
                Some(Curve::from(Line::from_points(Vec3::ZERO, p0, 3)));
            b.vertex_mut(v[1]).unwrap().point = p0;
            b.vertex_mut(v[2]).unwrap().point = p1;
        }
        let before = [b.vertex(v[0]).unwrap().point, b.vertex(v[2]).unwrap().point];
        let mut pc = PointClassification::new(ZONE_TOL_3D);
        pc.set_class_object(PointClassType::Vertex, Some(Ent(EntityRef::Vertex(v[1]))));
        pc.set_sss_point(sss);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        // the source point is the surf/surf/surf point, as the golden rows merge it
        pc.merge_into_brep(
            &mut k,
            sss,
            BrepMerge {
                brep: &mut b,
                target: EntityRef::Vertex(v[1]),
                handle: &Ent,
                notifications: &mut env,
                curve_ref: &|x, kind| ObjectRef {
                    key: ObjectKey(((kind as u64) << 32) | u64::from(x.index())),
                    type_code: kind,
                },
            },
        )
        .unwrap();
        (k, b, v, e, before)
    }

    /// A source point on a seam of the other object does not move a vertex the object
    /// already had (`PointClassification::set_src_on_seam`): only a vertex the merge makes by
    /// splitting an edge is kept at the source point. The chain's middle vertex v1 at
    /// (1, 0, 0), tolerance `ZONE_TOL_3D`, is merged with a source point half that tolerance
    /// beside it whose own zone is a quarter of it. The vertex's ball holds the source's
    /// (1 >= 1/4 + 1/2), so the merge's rule keeps the vertex at its point with its
    /// tolerance: it still ends both edges where they end.
    #[test]
    fn a_source_point_on_a_seam_leaves_an_existing_vertex_whose_zone_holds_it() {
        use crate::intersect::point_class::{BrepMerge, PointClassType, PointClassification};
        let mut k = Kernel::default();
        let (mut b, v, _) = chain(true, Vec3::X, Vec3::Y);
        let at = b.vertex(v[1]).unwrap().point;
        let src = at + Vec3::new(0.0, 0.0, ZONE_TOL_3D / 2.0);
        let mut pc = PointClassification::new(ZONE_TOL_3D / 4.0);
        pc.set_class_object(PointClassType::Vertex, Some(Ent(EntityRef::Vertex(v[1]))));
        pc.set_src_on_seam(true);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        pc.merge_into_brep(
            &mut k,
            src,
            BrepMerge {
                brep: &mut b,
                target: EntityRef::Vertex(v[1]),
                handle: &Ent,
                notifications: &mut env,
                curve_ref: &|x, kind| ObjectRef {
                    key: ObjectKey(((kind as u64) << 32) | u64::from(x.index())),
                    type_code: kind,
                },
            },
        )
        .unwrap();
        assert_eq!(b.vertex(v[1]).unwrap().point, at);
        assert_eq!(tolerance(&b, v[1]).unwrap(), ZONE_TOL_3D);
    }

    /// The chain's first edge, the line from the origin to `(2 x, 0, 0)`, split at its middle
    /// by a merge of the source point `gap` beside the middle, across the edge, with
    /// `on_seam` as `PointClassification::set_src_on_seam`: the new vertex's point and
    /// tolerance.
    fn split_beside(x: f64, gap: f64, on_seam: bool) -> (Point3, f64) {
        use crate::intersect::point_class::{BrepMerge, PointClassType, PointClassification};
        let mut k = Kernel::default();
        let (mut b, _, e) = chain(true, Vec3::new(2.0 * x, 0.0, 0.0), Vec3::Y);
        b.set_editing_enabled(true); // a closed body's edge is not split
        let mut pc = PointClassification::new(ZONE_TOL_3D);
        pc.set_class_object(PointClassType::Edge, Some(Ent(EntityRef::Edge(e[0]))));
        pc.set_t_param(0.5, false);
        pc.set_src_on_seam(on_seam);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        pc.merge_into_brep(
            &mut k,
            Vec3::new(x, 0.0, gap),
            BrepMerge {
                brep: &mut b,
                target: EntityRef::Edge(e[0]),
                handle: &Ent,
                notifications: &mut env,
                curve_ref: &|x, kind| ObjectRef {
                    key: ObjectKey(((kind as u64) << 32) | u64::from(x.index())),
                    type_code: kind,
                },
            },
        )
        .unwrap();
        let Some(Ent(EntityRef::Vertex(v))) = pc.object() else {
            panic!("the split made no vertex: {:?}", pc.object());
        };
        (b.vertex(v).unwrap().point, tolerance(&b, v).unwrap())
    }

    /// solidcraft#38173: a source point on a seam of the other object holds the vertex an edge
    /// split makes only where the two are two points. The scaled zero at `(x, 0, 0)` is
    /// `1e-12 (1 + x)`, and the seam test takes a vertex to be on the seam under 1e-9:
    /// - `x = 46`, gap 1.6e-14, two roundings of a coordinate there (one is 7.1e-15), under
    ///   4.7e-11: one point, so the vertex stays on the edge, as it does without the seam;
    /// - `x = 46`, gap 1e-8, a spline edge beside its sphere (#36678): on the seam point;
    /// - `x = 2000`, gap 1.5e-9, under the scaled zero there, 2.001e-9, but past 1e-9: on the
    ///   seam point, since the seam test would refuse the vertex beside it.
    #[test]
    fn a_split_vertex_moves_onto_a_seam_only_from_another_point() {
        let (at, tol) = split_beside(46.0, 1.6e-14, true);
        let (plain, plain_tol) = split_beside(46.0, 1.6e-14, false);
        assert_eq!(at, plain);
        assert_eq!(at.z.to_bits(), 0.0_f64.to_bits(), "on the edge: {at:?}");
        assert_eq!(tol.to_bits(), plain_tol.to_bits());
        for (x, gap) in [(46.0, 1e-8), (2000.0, 1.5e-9)] {
            let (at, _) = split_beside(x, gap, true);
            assert_eq!(at, Vec3::new(x, 0.0, gap));
        }
        let (beside, _) = split_beside(2000.0, 1.5e-9, false);
        assert_eq!(beside.z.to_bits(), 0.0_f64.to_bits(), "{beside:?}");
    }

    #[test]
    fn issue_21511_sss_point_carries_its_edge_ends() {
        // the issue's moves (0.36 to 24.5 off the edges' ends), each onto a line pair, a
        // natural-interval cubic and an interior-interval cubic
        for edge1 in 0..3 {
            for sss in [
                Point3::new(0.2, 0.3, 0.0),
                Point3::new(20.0, 3.0, 4.0),
                Point3::new(10.0, -10.0, 20.0),
            ] {
                let (k, b, v, e, before) = sss_merge(edge1, sss);
                // the far vertices did not move
                assert_eq!(b.vertex(v[0]).unwrap().point, before[0]);
                assert_eq!(b.vertex(v[2]).unwrap().point, before[1]);
                // the vertex is at `sss`, sized to the merged points alone: its ends at the
                // old point lie outside its ball, and only a carried end can be on it
                let moved = b.vertex(v[1]).unwrap();
                assert_eq!(moved.point, sss);
                assert!(moved.tolerance <= ZONE_TOL_3D, "{}", moved.tolerance);
                let (ok, far) = ends_on_vertices(&k, &b, &[v[0], v[1], v[2]]);
                assert!(ok, "edge1 {edge1} sss {sss:?}: {far:?}");
                // the far ends stay where they were, on their own vertices
                let c0 = b.edge(e[0]).unwrap().curve.as_ref().unwrap();
                assert_eq!(c0.evaluate_point(&k, 0.0).unwrap(), before[0]);
                let c1 = b.edge(e[1]).unwrap().curve.as_ref().unwrap();
                assert!(c1.evaluate_point(&k, 1.0).unwrap().distance(before[1]) < 1e-12);
                // a line stays a line; a cubic stays a cubic B-spline
                assert!(matches!(c0.kind(), CurveKind::Line(_)));
                if edge1 == 0 {
                    assert!(matches!(c1.kind(), CurveKind::Line(_)));
                } else {
                    let CurveKind::BSpline(s) = c1.kind() else {
                        panic!("edge 1 not a B-spline")
                    };
                    assert_eq!(s.degree().unwrap(), 3);
                }
                // the replaced curves read back their edge's tolerance
                for &x in &e {
                    let rec = b.edge(x).unwrap();
                    let c = rec.curve.as_ref().unwrap();
                    assert_eq!(c.owner_zone_tol_3d(), Some(rec.tolerance), "edge {x:?}");
                }
            }
        }
    }

    /// #21511: on an exact conic edge a surf/surf/surf point on the conic re-trims the
    /// edge (the ellipse kept, its start parameter moved to the point's), and one off it
    /// moves the end through a B-spline (no ellipse ends there).
    #[test]
    fn issue_21511_sss_point_on_a_conic_keeps_the_conic() {
        let on = Point3::new(2.0 * det::cos(PI / 6.0), det::sin(PI / 6.0), 0.0);
        let off = Point3::new(1.5, 0.9, 0.3);
        for (sss, stays_ellipse) in [(on, true), (off, false)] {
            let (k, b, v, e, _) = sss_merge(3, sss);
            assert_eq!(b.vertex(v[1]).unwrap().point, sss);
            let (ok, far) = ends_on_vertices(&k, &b, &[v[0], v[1], v[2]]);
            assert!(ok, "sss {sss:?}: {far:?}");
            let rec = b.edge(e[1]).unwrap();
            let c1 = rec.curve.as_ref().unwrap();
            // the far end stays on v2 at (0, 1, 0)
            let p1 = c1.evaluate_point(&k, rec.interval.max()).unwrap();
            assert!(p1.distance(Point3::new(0.0, 1.0, 0.0)) < 1e-12, "{p1:?}");
            if stays_ellipse {
                assert!(
                    matches!(c1.kind(), CurveKind::Ellipse(_)),
                    "{:?}",
                    c1.kind()
                );
                assert!(rec.interval.min() > c1.natural_interval().min());
            } else {
                // the edited spline is no elliptic arc any more
                let CurveKind::BSpline(s) = c1.kind() else {
                    panic!("{:?}", c1.kind())
                };
                assert_eq!(
                    s.form(),
                    crate::nurbs::b_spline_curve::BSplineCurveForm::Unspecified
                );
            }
            assert_eq!(c1.owner_zone_tol_3d(), Some(rec.tolerance));
        }
    }

    /// #21882: a classification `combine_in_brep` onto the chain's middle vertex `v1` with
    /// a propagated surf/surf/surf point `sss`.
    fn sss_combine(
        edge1: u8,
        sss: Point3,
    ) -> (Kernel, Brep, [VertexId; 4], [EdgeId; 2], [Point3; 2]) {
        use crate::intersect::point_class::{CombineBrep, PointClassType, PointClassification};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        if edge1 == 3 {
            let quarter = Extent1d::from_min_max(0.0, 90.0);
            let frame = crate::geom::axis2_placement::Axis2Placement::default();
            let c = Curve::from(
                crate::curve::ellipse::Ellipse::create_canonical(
                    &k,
                    &frame,
                    2.0,
                    1.0,
                    Some(&quarter),
                    None,
                )
                .unwrap(),
            );
            let iv = c.natural_interval();
            let (p0, p1) = (
                c.evaluate_point(&k, iv.min()).unwrap(),
                c.evaluate_point(&k, iv.max()).unwrap(),
            );
            let rec = b.edge_mut(e[1]).unwrap();
            rec.curve = Some(c);
            rec.interval = iv;
            b.edge_mut(e[0]).unwrap().curve =
                Some(Curve::from(Line::from_points(Vec3::ZERO, p0, 3)));
            b.vertex_mut(v[1]).unwrap().point = p0;
            b.vertex_mut(v[2]).unwrap().point = p1;
        } else if edge1 > 0 {
            let cp = |x: f64, y: f64| CPoint::new(x, y, 0.0, NOW);
            let (pw, knots) = if edge1 == 1 {
                let pw = vec![cp(1.0, 0.0), cp(1.4, 0.3), cp(0.8, 0.7), cp(1.0, 1.0)];
                (pw, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])
            } else {
                let pw = vec![
                    cp(1.0, -0.5),
                    cp(1.3, 0.0),
                    cp(0.7, 0.4),
                    cp(1.2, 0.8),
                    cp(0.9, 1.2),
                    cp(1.0, 1.6),
                ];
                (
                    pw,
                    vec![-1.0, -1.0, -1.0, -1.0, 0.5, 1.5, 2.0, 2.0, 2.0, 2.0],
                )
            };
            let c = Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(pw, 3, knots).unwrap(),
                3,
                false,
            ));
            let (p0, p1) = (
                c.evaluate_point(&k, 0.0).unwrap(),
                c.evaluate_point(&k, 1.0).unwrap(),
            );
            b.edge_mut(e[1]).unwrap().curve = Some(c);
            b.edge_mut(e[0]).unwrap().curve =
                Some(Curve::from(Line::from_points(Vec3::ZERO, p0, 3)));
            b.vertex_mut(v[1]).unwrap().point = p0;
            b.vertex_mut(v[2]).unwrap().point = p1;
        }
        let mut pc = PointClassification::new(ZONE_TOL_3D);
        pc.set_class_object(PointClassType::Vertex, Some(Ent(EntityRef::Vertex(v[1]))));

        let mut other = PointClassification::new(ZONE_TOL_3D);
        other.set_class_object(PointClassType::Point, None);
        other.set_sss_point(sss);

        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        let before = [b.vertex(v[0]).unwrap().point, b.vertex(v[2]).unwrap().point];
        pc.combine_in_brep(
            &other,
            CombineBrep {
                k: &k,
                brep: &mut b,
                target: EntityRef::Vertex(v[1]),
                handle: &Ent,
                notifications: &mut env,
            },
        )
        .unwrap();
        (k, b, v, e, before)
    }

    #[test]
    fn issue_21882_combine_in_brep_sss_point_carries_edge_ends() {
        for edge1 in 0..3 {
            for sss in [
                Point3::new(0.2, 0.3, 0.0),
                Point3::new(20.0, 3.0, 4.0),
                Point3::new(10.0, -10.0, 20.0),
            ] {
                let (k, b, v, e, before) = sss_combine(edge1, sss);
                let moved = b.vertex(v[1]).unwrap();
                assert_eq!(moved.point, sss);
                assert!(moved.tolerance <= ZONE_TOL_3D, "{}", moved.tolerance);
                let (ok, far) = ends_on_vertices(&k, &b, &[v[0], v[1], v[2]]);
                assert!(ok, "edge1 {edge1} sss {sss:?}: {far:?}");
                // the far ends stay where they were, on their own vertices
                let c0 = b.edge(e[0]).unwrap().curve.as_ref().unwrap();
                assert_eq!(c0.evaluate_point(&k, 0.0).unwrap(), before[0]);
                let c1 = b.edge(e[1]).unwrap().curve.as_ref().unwrap();
                assert!(c1.evaluate_point(&k, 1.0).unwrap().distance(before[1]) < 1e-12);
                assert!(matches!(c0.kind(), CurveKind::Line(_)));
                if edge1 == 0 {
                    assert!(matches!(c1.kind(), CurveKind::Line(_)));
                } else {
                    let CurveKind::BSpline(s) = c1.kind() else {
                        panic!("edge 1 not a B-spline")
                    };
                    assert_eq!(s.degree().unwrap(), 3);
                }
            }
        }
    }

    /// #21511: whether the point lies on the curve is decided by the global closest point,
    /// not by a foot near the old end. A wire unit-circle arc from 0° to 270° whose start
    /// vertex moves to the 180° point is re-trimmed to 180°..270° and stays a circle; a
    /// solve seeded at 0° stops there (the gap is normal to the tangent at the farthest
    /// point) and the arc became a B-spline.
    #[test]
    fn issue_21511_point_on_an_arc_far_from_the_old_end_keeps_the_arc() {
        let k = Kernel::default();
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let arc = Extent1d::from_min_max(0.0, 270.0);
        let frame = crate::geom::axis2_placement::Axis2Placement::default();
        let c = Curve::from(
            crate::curve::ellipse::Ellipse::create_canonical(
                &k,
                &frame,
                1.0,
                1.0,
                Some(&arc),
                None,
            )
            .unwrap(),
        );
        let iv = c.natural_interval();
        let p1 = c.evaluate_point(&k, iv.max()).unwrap();
        assert!(p1.distance(Point3::new(0.0, -1.0, 0.0)) < 1e-12, "{p1:?}");
        {
            let rec = b.edge_mut(e[1]).unwrap();
            rec.curve = Some(c);
            rec.interval = iv;
        }
        b.vertex_mut(v[2]).unwrap().point = p1;
        b.vertex_mut(v[1]).unwrap().point = Point3::new(-1.0, 0.0, 0.0);
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        carry_far_edge_ends(&k, &mut b, v[1], &mut env).unwrap();
        let (ok, far) = ends_on_vertices(&k, &b, &[v[0], v[1], v[2]]);
        assert!(ok, "{far:?}");
        let rec = b.edge(e[1]).unwrap();
        let c1 = rec.curve.as_ref().unwrap();
        assert!(
            matches!(c1.kind(), CurveKind::Ellipse(_)),
            "{:?}",
            c1.kind()
        );
        // 180° of the arc's 0°..270°
        let at_180 = iv.min() + (iv.max() - iv.min()) * (2.0 / 3.0);
        assert!(
            (rec.interval.min() - at_180).abs() < 1e-9,
            "{:?}",
            rec.interval
        );
        assert_eq!(rec.interval.max(), iv.max());
    }

    /// #21511 review: a cancelled closest-point solve is not "off the curve". A wire cubic
    /// B-spline edge (the solve runs the branch solver, which polls the kernel's token)
    /// whose start vertex moved off it: with the token cancelled, the carry returns
    /// `Cancelled` and leaves the B-spline as it was. Before, the solve's error read as
    /// `None` and the wire branch edited the curve after the caller had asked to stop.
    #[test]
    fn issue_21511_cancelled_point_on_curve_solve_is_passed_on() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let mut k = Kernel::default();
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let cp = |x: f64, y: f64| CPoint::new(x, y, 0.0, NOW);
        let pw = vec![cp(1.0, 0.0), cp(1.4, 0.3), cp(0.8, 0.7), cp(1.0, 1.0)];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let c = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(pw, 3, knots).unwrap(),
            3,
            false,
        ));
        let (p0, p1) = (
            c.evaluate_point(&k, 0.0).unwrap(),
            c.evaluate_point(&k, 1.0).unwrap(),
        );
        b.edge_mut(e[1]).unwrap().curve = Some(c);
        b.edge_mut(e[0]).unwrap().curve = Some(Curve::from(Line::from_points(Vec3::ZERO, p0, 3)));
        b.vertex_mut(v[2]).unwrap().point = p1;
        b.vertex_mut(v[1]).unwrap().point = Point3::new(1.5, 0.9, 0.3);
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        token.cancel();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        let r = carry_far_edge_ends(&k, &mut b, v[1], &mut env);
        assert!(matches!(r, Err(SolidError::Cancelled { .. })), "{r:?}");
        // the B-spline edge still starts at its old point
        let c1 = b.edge(e[1]).unwrap().curve.as_ref().unwrap();
        assert_eq!(c1.evaluate_point(&k, 0.0).unwrap(), p0);
    }

    /// #21511: a surf/surf/surf point at a closed curve's seam has two parameters. A wire
    /// edge on a full unit circle from 90° to 300° whose end vertex moves to the 0°/360°
    /// point is re-trimmed to 90°..360° and stays a circle; the closest-point solve names
    /// the seam 0°, which would make the interval decreasing, and the arc became a B-spline.
    #[test]
    fn issue_21511_point_at_a_circle_seam_keeps_the_circle() {
        let k = Kernel::default();
        let (mut b, v, e) = chain(true, Vec3::X, Vec3::Y);
        let frame = crate::geom::axis2_placement::Axis2Placement::default();
        let c = Curve::from(
            crate::curve::ellipse::Ellipse::create_canonical(&k, &frame, 1.0, 1.0, None, None)
                .unwrap(),
        );
        let nat = c.natural_interval();
        let at = |deg: f64| nat.min() + (nat.max() - nat.min()) * (deg / 360.0);
        let iv = Extent1d::from_min_max(at(90.0), at(300.0));
        let seam = c.evaluate_point(&k, nat.max()).unwrap();
        assert!(
            seam.distance(Point3::new(1.0, 0.0, 0.0)) < 1e-12,
            "{seam:?}"
        );
        {
            let rec = b.edge_mut(e[1]).unwrap();
            rec.curve = Some(c);
            rec.interval = iv;
        }
        b.vertex_mut(v[2]).unwrap().point = seam;
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        carry_far_edge_ends(&k, &mut b, v[2], &mut env).unwrap();
        let (ok, far) = ends_on_vertices(&k, &b, &[v[2]]);
        assert!(ok, "{far:?}");
        let rec = b.edge(e[1]).unwrap();
        let c1 = rec.curve.as_ref().unwrap();
        assert!(
            matches!(c1.kind(), CurveKind::Ellipse(_)),
            "{:?}",
            c1.kind()
        );
        assert_eq!(rec.interval.min(), iv.min());
        assert_eq!(rec.interval.max(), nat.max());
    }

    /// #21511: an end exactly the vertex tolerance off (`d == tol`) is outside the ball by
    /// the certified bound `cover_merged_ends` uses, so it is carried, not left between the
    /// two tests (neither carried nor covered, past half the tolerance).
    #[test]
    fn issue_21511_end_at_exactly_the_tolerance_is_carried() {
        let k = Kernel::default();
        let (mut b, v, _) = chain(true, Vec3::X, Vec3::Y);
        // a power of two, so the distance to (1, 0, 0) is exactly `tol`
        let tol = det::powi(0.5_f64, 20);
        {
            let rec = b.vertex_mut(v[1]).unwrap();
            rec.point = Point3::new(1.0, 0.0, tol);
            rec.tolerance = tol;
        }
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = crate::topology::edge::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &crate::topology::loopuse::notify_ref,
        };
        carry_far_edge_ends(&k, &mut b, v[1], &mut env).unwrap();
        cover_merged_ends(&k, &mut b, v[1]).unwrap();
        let (ok, far) = ends_on_vertices(&k, &b, &[v[0], v[1], v[2]]);
        assert!(ok, "{far:?}");
    }

    /// #21898 case 1: two wire line segments on the x-axis, `[0, 1]` and `[1, 2]`, share v1
    /// at `x = 1`, and the merge moves v1 to `x = 3`. The first segment's edit to end at
    /// `x = 3` would run it through v2 at `x = 2`, which it does not bound: that edit is not
    /// kept, and the segment is left as before the carry. The edit is the line redrawn to
    /// `x = 3` when the line is bounded to the segment, and the re-trim to `[0, 3]` when the
    /// line's domain runs on past it: both are tested. The second segment's own edit, the
    /// line from `x = 3` back to v2, reaches nothing it does not bound and is kept.
    #[test]
    fn issue_21898_a_carried_wire_end_does_not_run_through_a_neighbours_vertex() {
        for wide in [false, true] {
            let k = Kernel::default();
            let (mut b, v, e) = chain(true, Vec3::X, Vec3::X);
            if wide {
                // the same lines through the same points over [0, 1] of the domain [-5, 5]
                for (i, x) in e.into_iter().enumerate() {
                    let a = Point3::new(i as f64, 0.0, 0.0);
                    let mut line = Line::from_points(a, a + Vec3::X, 3);
                    line.set_analytic_domain(Extent1d::from_min_max(-5.0, 5.0));
                    let rec = b.edge_mut(x).unwrap();
                    rec.curve = Some(Curve::from(line));
                    rec.interval = Extent1d::from_min_max(0.0, 1.0);
                }
            }
            let at = Point3::new(3.0, 0.0, 0.0);
            b.vertex_mut(v[1]).unwrap().point = at;
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut env = crate::topology::edge::NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &crate::topology::loopuse::notify_ref,
            };
            carry_far_edge_ends(&k, &mut b, v[1], &mut env).unwrap();
            let end_points = |x: EdgeId| {
                let rec = b.edge(x).unwrap();
                let c = rec.curve.as_ref().unwrap();
                [
                    c.evaluate_point(&k, rec.interval.min()).unwrap(),
                    c.evaluate_point(&k, rec.interval.max()).unwrap(),
                ]
            };
            // the first segment still ends at x = 1: it does not reach v2 at x = 2
            let [p0, p1] = end_points(e[0]);
            assert!(p0.distance(Point3::ZERO) < 1e-12, "wide {wide}: {p0:?}");
            assert!(p1.distance(Point3::X) < 1e-12, "wide {wide}: {p1:?}");
            // the second runs from the moved vertex back to v2
            let [q0, q1] = end_points(e[1]);
            let half = 0.5 * b.vertex(v[1]).unwrap().tolerance;
            assert!(q0.distance(at) <= half, "wide {wide}: {q0:?}");
            assert!(
                q1.distance(Point3::new(2.0, 0.0, 0.0)) < 1e-12,
                "wide {wide}: {q1:?}"
            );
        }
    }

    /// #21898 case 2: a face-used edge's re-trim must stay on its faces' surfaces over the
    /// faces' domains. The edge of the unit box from the origin to the corner at `(1, 0, 0)`
    /// takes a line whose domain runs on past the corner. Its two faces' domains are the
    /// box's `[0, 1]` squares. The corner moved to `(1.5, 0, 0)` lies on that line past both
    /// faces' domains: the re-trim to it is not kept. An edge that ends at `x = 0.5` and
    /// grows to the corner moved to `(0.8, 0, 0)` stays inside both squares: that re-trim is
    /// kept. The corner moved to `(0.5, 0, 0)` shortens the edge, and that re-trim is kept.
    #[test]
    fn issue_21898_a_face_edge_is_not_re_trimmed_off_its_faces_surfaces() {
        // (the corner's new point, how far along x the edge reaches before the carry, kept)
        for (to, reach, carried) in [
            (Point3::new(1.5, 0.0, 0.0), 1.0, false),
            (Point3::new(0.8, 0.0, 0.0), 0.5, true),
            (Point3::new(0.5, 0.0, 0.0), 1.0, true),
        ] {
            let mut k = Kernel::default();
            let mut b =
                crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                    .unwrap();
            let corner = *b
                .vertex_list()
                .iter()
                .find(|&&w| b.vertex(w).unwrap().point.distance(Point3::X) < 1e-12)
                .unwrap();
            // the edge along the x-axis, from the origin to the corner
            let on_x = edges(&b, corner, None)
                .unwrap()
                .into_iter()
                .find(|&x| {
                    let rec = b.edge(x).unwrap();
                    let c = rec.curve.as_ref().unwrap();
                    [rec.interval.min(), rec.interval.max()]
                        .iter()
                        .any(|&t| c.evaluate_point(&k, t).unwrap().distance(Point3::ZERO) < 1e-12)
                })
                .unwrap();
            let faces = crate::topology::edge::faces(&b, on_x, None).unwrap();
            assert_eq!(faces.len(), 2);
            // the box's own line spans only the edge; the planes' intersection line runs on
            // past it, as a boolean's intersection edge does: the edge takes that line,
            // through the same two points over [0, 1] of its domain [-2, 3], over the part of
            // [0, 1] that reaches `reach` along x
            {
                let rec = b.edge(on_x).unwrap();
                let c = rec.curve.as_ref().unwrap();
                let [p0, p1] = [rec.interval.min(), rec.interval.max()]
                    .map(|t| c.evaluate_point(&k, t).unwrap());
                let mut line = Line::from_points(p0, p1, 3);
                line.set_analytic_domain(Extent1d::from_min_max(-2.0, 3.0));
                assert_eq!(line.natural_interval(), Extent1d::from_min_max(-2.0, 3.0));
                let interval = if p0.distance(Point3::ZERO) < 1e-12 {
                    Extent1d::from_min_max(0.0, reach)
                } else {
                    Extent1d::from_min_max(1.0 - reach, 1.0)
                };
                let rec = b.edge_mut(on_x).unwrap();
                rec.curve = Some(Curve::from(line));
                rec.interval = interval;
            }
            b.vertex_mut(corner).unwrap().point = to;
            let mut records = crate::topology::topology::NotifyRecords::new();
            let mut attributes = AttributeStore::default();
            let mut env = crate::topology::edge::NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &crate::topology::loopuse::notify_ref,
            };
            carry_far_edge_ends(&k, &mut b, corner, &mut env).unwrap();
            let rec = b.edge(on_x).unwrap();
            let c = rec.curve.as_ref().unwrap();
            let ends =
                [rec.interval.min(), rec.interval.max()].map(|t| c.evaluate_point(&k, t).unwrap());
            let half = 0.5 * b.vertex(corner).unwrap().tolerance;
            let reached = ends.iter().any(|p| p.distance(to) <= half);
            assert_eq!(reached, carried, "to {to:?}: {ends:?}");
            // every point of the edge stays in the unit box, where its faces' domains are
            for p in ends {
                for c in [p.x, p.y, p.z] {
                    assert!((-1e-12..=1.0 + 1e-12).contains(&c), "to {to:?}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn poles_at_finds_closed_sphere_poles_and_ignores_off_pole_points() {
        let mut k = Kernel::default();
        let ball =
            crate::primitive::api_primitives::create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let pole_v = ball
            .vertices()
            .ids()
            .find(|&v| ball.vertex(v).unwrap().point.z > 0.0)
            .unwrap();
        let north = Point3::new(0.0, 0.0, 10.0);
        let at_pole = poles_at(&k, &ball, pole_v, north).unwrap();
        assert_eq!(at_pole.len(), 1, "north pole should report one pole side");
        let off_pole = Point3::new(1e-5, 0.0, 10.0);
        assert!(
            poles_at(&k, &ball, pole_v, off_pole).unwrap().is_empty(),
            "point 1e-5 off the north pole must not classify as on-pole"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
