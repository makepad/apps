
    use super::*;
    use crate::nurbs::crv_basic::Curve as NlCurve;
    use crate::nurbs::math::{CPoint, NOW, NOZ};

    #[test]
    fn nearly_isoparametric_gap_uses_a_containing_strip() {
        use crate::nurbs::srf_basic::Surface as NlSurface;

        let k = Kernel::default();
        let height = 0.00044;
        let net = [0.0, 1.0].map(|u| [0.0, height].map(|v| CPoint::new(u, v, 0.0, NOW)).to_vec());
        let patch = NlSurface::new(
            net.to_vec(),
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, height, height],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(patch, false));
        let u = 0.125_f64;
        let start = Point2::new(u, 0.0);
        let end = Point2::new(f64::from_bits(u.to_bits() + 1), height);
        let a = surface.evaluate_point(&k, start).unwrap();
        let z = surface.evaluate_point(&k, end).unwrap();
        assert!(is_loop_uv_gap_within_tolerance(&k, &surface, start, end, a, z, 0.0005).unwrap());
        assert!(!is_loop_uv_gap_within_tolerance(&k, &surface, start, end, a, z, 0.0004).unwrap());
    }

    #[test]
    fn a_blend_gap_reserves_the_certified_distance_from_its_net() {
        let (k, blend) = crate::surface::extend::tests::round_blend(1, true);
        let bound = blend.bound();
        let net = Surface::from(blend.net().clone());
        let surface = Surface::from(blend);
        // Finite length along the straight generator and a one-ulp gap across it.
        let start = Point2::new(0.25, 0.5);
        let end = Point2::new(0.5, crate::geom::certified::next_up(start.y));
        let a = surface.evaluate_point(&k, start).unwrap();
        let z = surface.evaluate_point(&k, end).unwrap();
        let distance = a.distance(z);
        let fits = |s: &Surface, tol| {
            is_loop_uv_gap_within_tolerance(&k, s, start, end, a, z, tol).unwrap()
        };
        assert!(fits(&net, distance + bound / 2.0));
        assert!(!fits(&surface, distance + bound / 2.0));
        assert!(fits(&surface, distance + 2.0 * bound));
    }

    #[test]
    fn original_g1_trim_retains_surface_identity_and_issued_face_owner() {
        use crate::curve::line::Line;
        use crate::geom::attribute::AttributeStore;
        use crate::surface::plane::Plane;
        use crate::topology::brep::{p1, p3};
        use crate::topology::edge::NotifyEnv;

        let mut k = Kernel::default();
        let mut b = p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT).unwrap();
        let serial = p3::notify_serial(&mut k.context, &mut b).unwrap();
        let key_of = |entity| p3::topology_ref(serial, entity);
        let mut records = crate::topology::topology::NotifyRecords::new();
        p3::seed_records(&mut records, &b, &key_of);
        let mut attributes = AttributeStore::default();
        let mut surface = Surface::new(SurfaceKind::Plane(Plane::from_normal(
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
        )));
        let original_key = k
            .context
            .geometry_key(surface.notify_identity_slot())
            .unwrap();
        let uv = [
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 0.0),
            Point2::new(1.0, 1.0),
            Point2::new(0.0, 1.0),
        ];
        let points = uv.map(|p| surface.evaluate_point(&k, p).unwrap());
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let curves = (0..4)
            .map(|i| {
                Curve::from(
                    Line::create_line_segment(3, points[i], points[(i + 1) % 4], Some(&interval))
                        .unwrap(),
                )
            })
            .collect();
        let input = TrimInput {
            loop_counts: vec![4],
            curves,
            orientations: vec![OrientType::Same; 4],
            loop_points: Vec::new(),
            surface,
            uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            surface_orientation: OrientType::Same,
        };
        let region = b.infinite_region();
        // This is the original public trim entry, not a constructor control. No
        // callbacks are requested; keys still come from the actual kernel context.
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key_of,
        };
        let made = trim_surface_with_model_space_curves(
            &mut k, &mut b, region, 1.0e-5, input, true, false, false, &mut env,
        )
        .unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(p1::vertices(&b, None).unwrap().len(), 4);
        assert_eq!(p1::edges(&b, None).unwrap().len(), 4);
        assert_eq!(p1::faces(&b, None).unwrap(), made);
        assert_eq!(b.tolerance(), 1.0e-5);
        let face = made[0];
        let installed = b.face(face).unwrap().surface.as_ref().unwrap();
        assert_eq!(
            (installed.notify_key(), installed.owner()),
            (Some(original_key), Some(key_of(EntityRef::Face(face)))),
            "the original surface must remain the face's surface under the caller's issued owner"
        );
    }

    #[test]
    fn retained_original_trim_records_consumption_and_installation() {
        use crate::curve::line::Line;
        use crate::geom::attribute::AttributeStore;
        use crate::surface::plane::Plane;
        use crate::topology::brep::{p1, p3};
        use crate::topology::edge::NotifyEnv;

        // 0 success; 1 native early null region; 2 native early non-G1;
        // 3 face-builder validation failure after its ownership handoff;
        // 4 a real degenerate curve makes an edgeless face, then repair fails.
        for mode in 0..5 {
            let mut k = Kernel::default();
            let mut b = p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT).unwrap();
            let serial = p3::notify_serial(&mut k.context, &mut b).unwrap();
            let key_of = |entity| p3::topology_ref(serial, entity);
            let mut records = crate::topology::topology::NotifyRecords::new();
            p3::seed_records(&mut records, &b, &key_of);
            let mut attributes = AttributeStore::default();
            let mut surface = if mode == 2 {
                let net = (0..3)
                    .map(|i| {
                        (0..2)
                            .map(|j| {
                                CPoint::new(
                                    0.5 * f64::from(i),
                                    f64::from(j),
                                    if i == 1 { 0.25 } else { 0.0 },
                                    1.0,
                                )
                            })
                            .collect()
                    })
                    .collect();
                let nurb = crate::nurbs::srf_basic::Surface::new(
                    net,
                    1,
                    1,
                    vec![0.0, 0.0, 0.5, 1.0, 1.0],
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap();
                Surface::from(BSplineSurface::from_nurb(nurb, false))
            } else {
                Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)))
            };
            let original_key = k
                .context
                .geometry_key(surface.notify_identity_slot())
                .unwrap();
            let uv = [
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 0.0),
                Point2::new(1.0, 1.0),
                Point2::new(0.0, 1.0),
            ];
            let points = uv.map(|p| surface.evaluate_point(&k, p).unwrap());
            let interval = Extent1d::from_min_max(0.0, 1.0);
            let curves = (0..4)
                .map(|i| {
                    Curve::from(
                        Line::create_line_segment(
                            3,
                            points[i],
                            points[(i + 1) % 4],
                            Some(&interval),
                        )
                        .unwrap(),
                    )
                })
                .collect();
            let curves = if mode == 4 {
                let point = CPoint::new(0.0, 0.0, 0.0, NOW);
                let curve = NlCurve::new(vec![point, point], 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
                vec![Curve::from(BSplineCurve::from_nurb(curve, 3, false))]
            } else {
                curves
            };
            let input = TrimCurvesInput {
                loop_counts: if mode == 3 {
                    Vec::new()
                } else if mode == 4 {
                    vec![1]
                } else {
                    vec![4]
                },
                curves,
                orientations: vec![OrientType::Same; 4],
                loop_points: Vec::new(),
                uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                surface_orientation: OrientType::Same,
            };
            let mut transfer = TrimSurfaceTransfer::new(surface);
            let region = if mode == 1 { None } else { b.infinite_region() };
            let mut env = NotifyEnv {
                records: &mut records,
                attributes: &mut attributes,
                context: None,
                key_of: &key_of,
            };
            let result = trim_surface_with_model_space_curves_transfer(
                &mut k,
                &mut b,
                region,
                1e-5,
                input,
                &mut transfer,
                &mut env,
            );
            match transfer.into_location().unwrap() {
                TrimSurfaceLocation::Installed(face) => {
                    if mode == 4 {
                        assert!(result
                            .as_ref()
                            .is_err_and(|e| e.upstream_status() == Some(crate::error::SM_ERR)));
                        assert_eq!(p1::faces(&b, None).unwrap(), vec![face]);
                        assert!(b.face(face).unwrap().loops.is_empty());
                    } else {
                        assert_eq!(mode, 0);
                        assert_eq!(result.unwrap(), vec![face]);
                        assert_eq!(p1::vertices(&b, None).unwrap().len(), 4);
                        assert_eq!(p1::edges(&b, None).unwrap().len(), 4);
                    }
                    let installed = b.face(face).unwrap().surface.as_ref().unwrap();
                    assert_eq!(installed.notify_key(), Some(original_key));
                    assert_eq!(installed.owner(), Some(key_of(EntityRef::Face(face))));
                    assert_eq!(
                        b.geometry_owner_keys.get(&EntityRef::Face(face)),
                        Some(&key_of(EntityRef::Face(face)))
                    );
                }
                TrimSurfaceLocation::Destroyed => {
                    assert!(mode == 1 || mode == 2);
                    let code = if mode == 1 {
                        SM_ERR_NULL_POINTER
                    } else {
                        crate::error::SM_ERR
                    };
                    assert!(result
                        .as_ref()
                        .is_err_and(|e| e.upstream_status() == Some(code)));
                    assert!(p1::faces(&b, None).unwrap().is_empty());
                }
                TrimSurfaceLocation::Owned(surface) => {
                    assert_eq!(mode, 3);
                    assert!(result.is_err());
                    assert_eq!(surface.notify_key(), Some(original_key));
                    assert_eq!(surface.owner(), None);
                }
            }
        }
    }

    fn uv_line(a: [f64; 2], b: [f64; 2]) -> Curve {
        let pw = vec![
            CPoint::new(a[0], a[1], NOZ, NOW),
            CPoint::new(b[0], b[1], NOZ, NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nl, 2, false))
    }

    fn line3(a: [f64; 3], b: [f64; 3]) -> Curve {
        let pw = vec![
            CPoint::new(a[0], a[1], a[2], NOW),
            CPoint::new(b[0], b[1], b[2], NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nl, 3, false))
    }

    /// The exact homogeneous control points of the native fixture
    /// `mirror_rational_divides_twice`: a 2D rational quadratic whose middle control
    /// point is `(0.5, 0.5, NOZ, w)`, i.e. the Euclidean point `(0.5/w, 0.5/w)`.
    fn mirror_rational_fixture_curve() -> Curve {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let pw = vec![
            CPoint::new(0.0, 0.0, NOZ, 1.0),
            CPoint::new(0.5, 0.5, NOZ, w),
            CPoint::new(1.0, 0.0, NOZ, 1.0),
        ];
        let nl = NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nl, 2, false))
    }

    /// A rational quadratic built from known Euclidean control points and weights
    /// (`CPoint` is homogeneous, so each point is stored as `(w*x, w*y, NOZ, w)`).
    fn mirror_rational_euclidean_curve() -> (Curve, [[f64; 2]; 3], [f64; 3]) {
        let points = [[0.0, 0.0], [0.5, 0.5], [1.0, 0.0]];
        let weights = [1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0];
        let pw = points
            .iter()
            .zip(weights)
            .map(|(p, w)| CPoint::new(w * p[0], w * p[1], NOZ, w))
            .collect();
        let nl = NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
        (
            Curve::from(BSplineCurve::from_nurb(nl, 2, false)),
            points,
            weights,
        )
    }

    /// The rational quadratic Bernstein value of known Euclidean control points.
    fn rational_quadratic(points: &[[f64; 2]; 3], weights: &[f64; 3], t: f64) -> [f64; 2] {
        let mt = 1.0 - t;
        let b = [mt * mt, 2.0 * mt * t, t * t];
        let den = b[0] * weights[0] + b[1] * weights[1] + b[2] * weights[2];
        let mut out = [0.0; 2];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = (b[0] * weights[0] * points[0][i]
                + b[1] * weights[1] * points[1][i]
                + b[2] * weights[2] * points[2][i])
                / den;
        }
        out
    }

    fn assert_close(got: f64, want: f64, what: &str) {
        if want == 0.0 {
            assert_eq!(got, 0.0, "{what}: got {got:?}, want exactly 0");
            return;
        }
        let tol = 1e-10 * got.abs().max(want.abs());
        assert!(
            (got - want).abs() <= tol,
            "{what}: got {got:?}, want {want:?}"
        );
    }

    /// `mirror_curve` with the WR-98 fix must reflect the rational curve: canonical
    /// Euclidean control points reflect in `side` and keep every other component, the
    /// weights, knots and degree; evaluation follows the same reflection.
    fn assert_mirror_rational(
        k: &Kernel,
        curve: &mut Curve,
        side: SurfParamType,
        low: f64,
        high: f64,
    ) {
        let coord = usize::from(side != SurfParamType::U);
        let before = bspline_of(curve).unwrap().canonical().unwrap();
        assert_eq!(before.control_points.len(), 3);
        assert_eq!(before.weights.len(), 3);
        let ts = [0.0, 0.25, 0.5, 0.75, 1.0];
        let original: Vec<Point3> = ts
            .iter()
            .map(|&t| curve.evaluate_point(k, t).unwrap())
            .collect();

        mirror_curve(k, curve, side, low, high, 0.0).unwrap();

        let after = bspline_of(curve).unwrap().canonical().unwrap();
        assert_eq!(after.dim, 2);
        assert_eq!(after.degree, before.degree);
        assert_eq!(after.knots, before.knots);
        assert_eq!(after.knot_multiplicities, before.knot_multiplicities);
        assert_eq!(after.weights, before.weights, "weights must be preserved");
        for (index, (old, new)) in before
            .control_points
            .iter()
            .zip(&after.control_points)
            .enumerate()
        {
            for i in 0..3 {
                let want = if i == coord {
                    high - (old.component(i) - low)
                } else {
                    old.component(i)
                };
                assert_close(
                    new.component(i),
                    want,
                    &format!("control point {index} component {i}"),
                );
            }
        }

        for (&t, old) in ts.iter().zip(&original) {
            let mut want = *old;
            let c = want.component(coord);
            *want.component_mut(coord).unwrap() = high - (c - low);
            let got = curve.evaluate_point(k, t).unwrap();
            for i in 0..3 {
                assert_close(
                    got.component(i),
                    want.component(i),
                    &format!("t={t} component {i}"),
                );
            }
        }
    }

    /// The same invariant on a curve whose Euclidean control points and weights are
    /// known independently, checked against a rational Bernstein oracle.
    fn assert_mirror_rational_analytic(k: &Kernel, side: SurfParamType, low: f64, high: f64) {
        let coord = usize::from(side != SurfParamType::U);
        let (mut curve, points, weights) = mirror_rational_euclidean_curve();
        let ts = [0.0, 0.25, 0.5, 0.75, 1.0];
        for &t in &ts {
            let want = rational_quadratic(&points, &weights, t);
            let got = curve.evaluate_point(k, t).unwrap();
            assert_close(got.x, want[0], &format!("before t={t} x"));
            assert_close(got.y, want[1], &format!("before t={t} y"));
        }

        mirror_curve(k, &mut curve, side, low, high, 0.0).unwrap();

        for &t in &ts {
            let mut want = rational_quadratic(&points, &weights, t);
            want[coord] = high - (want[coord] - low);
            let got = curve.evaluate_point(k, t).unwrap();
            assert_close(got.x, want[0], &format!("after t={t} x"));
            assert_close(got.y, want[1], &format!("after t={t} y"));
        }
    }

    // A closed topological edge with a small geometric trim gap at its vertex.
    fn vertex_gap_loop(gap: f64, vertex_tol: f64, same_vertex: bool) -> (Brep, LoopId) {
        use crate::topology::{
            Edge, Edgeuse, EdgeuseOwner, Loop, Loopuse, LoopuseStart, Vertex, Vertexuse,
            VertexuseId,
        };
        let mut b = Brep::new();
        let v = b
            .add_vertex_record(Vertex {
                point: Vec3::ZERO,
                tolerance: vertex_tol,
                ..Vertex::default()
            })
            .unwrap();
        let other = if same_vertex {
            v
        } else {
            b.add_vertex_record(Vertex {
                point: Vec3::new(gap, 0.0, 0.0),
                tolerance: vertex_tol,
                ..Vertex::default()
            })
            .unwrap()
        };
        let e = b
            .add_edge_record(Edge {
                vertices: [v, other],
                curve: None,
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 5.8e-6,
                edgeuses: vec![EdgeuseId::from_index(0), EdgeuseId::from_index(1)],
            })
            .unwrap();
        let l = b
            .add_loop_record(Loop {
                face: FaceId::from_index(0),
                edges: Vec::new(),
                loopuse: Some(crate::topology::LoopuseId::from_index(0)),
            })
            .unwrap();
        let lu = b
            .add_loopuse_record(Loopuse {
                loop_: Some(l),
                start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(0))),
                ..Loopuse::default()
            })
            .unwrap();
        for (i, vertex) in [v, other].into_iter().enumerate() {
            let eu = EdgeuseId::from_index(i as u32);
            b.add_vertexuse_record(Vertexuse {
                vertex: Some(vertex),
                ..Vertexuse::default()
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Loopuse(Some(lu)),
                ccw: Some(eu),
                cw: Some(eu),
                vertexuse: Some(VertexuseId::from_index(i as u32)),
                orientation: if i == 0 {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                },
                uv_trim_curve: (i == 0).then(|| uv_line([0.0, 0.0], [gap, 0.0])),
                ..Edgeuse::default()
            })
            .unwrap();
        }
        (b, l)
    }

    #[test]
    fn issue_476_loop_gap_uses_shared_vertex_tolerance() {
        let k = Kernel::default();
        let surface = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        for (gap, vertex_tol, same_vertex, expected) in [
            (1.3e-5, 2.6e-5, true, 0),
            (2.6e-5, 2.6e-5, true, 0),
            (2.61e-5, 2.6e-5, true, 0),
            (3.19e-5, 2.6e-5, true, 3), // One endpoint exceeds vertex + edge zone.
            (1.3e-5, 1e-6, true, 3),
            (1e-5, 1e-6, true, 0), // Existing edge intersection tolerance remains valid.
            (1.3e-5, 2.6e-5, false, 3), // Unrelated vertices cannot bridge the gap.
        ] {
            for start in 0..2 {
                let (mut b, l) = vertex_gap_loop(gap, vertex_tol, same_vertex);
                b.loopuse_mut(crate::topology::LoopuseId::from_index(0))
                    .unwrap()
                    .start =
                    crate::topology::LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(start)));
                assert_eq!(
                    check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(),
                    expected,
                    "gap={gap}, vertex_tol={vertex_tol}, shared={same_vertex}, start={start}"
                );
            }
        }
    }

    #[test]
    fn issue_476_loop_junction_uses_previous_end_not_previous_start() {
        use crate::topology::{Edge, Edgeuse, VertexId, Vertexuse, VertexuseId};
        let k = Kernel::default();
        let (mut b, l) = vertex_gap_loop(1.3e-5, 2.6e-5, false);
        // The first edge leaves a tight vertex; its far end joins the second edge
        // at the widened vertex. Looking at the previous start gives the wrong limit.
        b.vertex_mut(VertexId::from_index(0)).unwrap().tolerance = 1e-6;
        b.edgeuse_mut(EdgeuseId::from_index(0))
            .unwrap()
            .uv_trim_curve = Some(uv_line([0.0, 0.0], [0.5, 0.0]));
        let e = b
            .add_edge_record(Edge {
                vertices: [VertexId::from_index(1), VertexId::from_index(0)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 5.8e-6,
                curve: None,
                edgeuses: vec![EdgeuseId::from_index(2), EdgeuseId::from_index(3)],
            })
            .unwrap();
        for (i, vertex) in [(2, 1), (3, 0)] {
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(VertexId::from_index(vertex)),
                    ..Vertexuse::default()
                })
                .unwrap();
            let mut eu: Edgeuse = b.edgeuse(EdgeuseId::from_index(i - 2)).unwrap().clone();
            eu.edge = Some(e);
            eu.vertexuse = Some(vu);
            eu.uv_trim_curve = (i == 2).then(|| uv_line([0.5 + 1.3e-5, 0.0], [0.0, 0.0]));
            b.add_edgeuse_record(eu).unwrap();
        }
        for (a, c) in [(0, 2), (2, 0), (1, 3), (3, 1)] {
            let eu = b.edgeuse_mut(EdgeuseId::from_index(a)).unwrap();
            eu.ccw = Some(EdgeuseId::from_index(c));
            eu.cw = eu.ccw;
        }
        let surface = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::Z,
        ));
        // FromNormal chooses its own UV axes: UV (0.5, 0) need not map to
        // world (0.5, 0, 0). Put the shared vertex at the actual trim endpoint.
        b.vertex_mut(VertexId::from_index(1)).unwrap().point =
            surface.evaluate_point(&k, Point2::new(0.5, 0.0)).unwrap();
        for start in 0..4 {
            b.loopuse_mut(crate::topology::LoopuseId::from_index(0))
                .unwrap()
                .start = crate::topology::LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(start)));
            assert_eq!(
                check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(),
                0,
                "loop start edge use {start}"
            );
        }
        // Missing endpoint topology must fall back to the edges, not another vertex.
        b.vertexuse_mut(VertexuseId::from_index(2)).unwrap().vertex = None;
        assert_eq!(check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(), 3);
    }

    #[test]
    fn issue_530_projected_rotational_sweep_loops_cross_periodic_seams() {
        for (start, end) in [
            ([2.0, 0.0, 0.0], [2.0, 0.0, 3.0]),
            ([2.0, 0.0, 0.0], [1.0, 0.0, 3.0]),
            ([1.0, 0.0, 0.0], [2.0, 0.0, 3.0]),
        ] {
            let mut k = Kernel::default();
            let mut b =
                crate::topology::brep::p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT)
                    .unwrap();
            crate::primitive::primitive_creation::p1::analytic_rotational_sweep(
                &mut k,
                &mut b,
                &line3(start, end),
                Vec3::ZERO,
                Vec3::Z,
            )
            .unwrap();
            let loops: Vec<_> = b.loops().iter().map(|(id, _)| id).collect();
            assert!(!loops.is_empty());
            let mut mixed_seams = 0;
            for l in loops {
                let eus = loop_edgeuses(&b, l).unwrap();
                assert!(!eus.is_empty());
                assert!(eus
                    .iter()
                    .all(|&eu| eu1::uv_trim_curve(&b, eu).unwrap().0.is_none()));
                let surface = b
                    .face(b.loop_(l).unwrap().face)
                    .unwrap()
                    .surface
                    .clone()
                    .unwrap();
                assert_eq!(
                    check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(),
                    0,
                    "profile {start:?} -> {end:?}"
                );
                // One seam retains its exact curve on the far side, while its
                // neighbours' vertex projections choose the near side.
                for eu in eus {
                    let (mut a, mut z) = edge_uv_ends(&k, &mut b, eu).unwrap();
                    if a.y == z.y {
                        continue;
                    }
                    a.x = surface.natural_uv_domain_if_built().max().x;
                    z.x = a.x;
                    if eu1::orientation(&b, eu).unwrap() == OrientType::Opposite {
                        core::mem::swap(&mut a, &mut z);
                    }
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve =
                        Some(uv_line([a.x, a.y], [z.x, z.y]));
                    assert_eq!(
                        check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(),
                        0,
                        "mixed seam {eu:?}, profile {start:?} -> {end:?}"
                    );
                    mixed_seams += 1;
                    // A short physical gap must still fail after lifting the U
                    // representative (including at a clamped surface boundary).
                    a.y += 0.001;
                    z.y += 0.001;
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve =
                        Some(uv_line([a.x, a.y], [z.x, z.y]));
                    let mut reports = AssertArray::new();
                    assert_eq!(
                        check_loop(&k, &mut b, &surface, l, 1e-5, Some(&mut reports)).unwrap(),
                        3
                    );
                    assert!(!reports.is_empty());
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
                }
                // An exact UV polygon with one deliberately misplaced seam must
                // retain its failure, even though both seam sides map to the same
                // points in 3D. No endpoint here comes from projection.
                let eus = loop_edgeuses(&b, l).unwrap();
                let d = surface.natural_uv_domain_if_built();
                let (u0, u1, v0, v1) = (d.min().x, d.max().x, d.min().y, d.max().y);
                let corners = [
                    ([u0, v1], [u0, v0]),
                    ([u0, v0], [u1, v0]),
                    ([u1, v0], [u1, v1]),
                    ([u1, v1], [u0, v1]),
                ];
                assert_eq!(eus.len(), corners.len());
                for (&eu, (mut a, mut z)) in eus.iter().zip(corners) {
                    if eu1::orientation(&b, eu).unwrap() == OrientType::Opposite {
                        core::mem::swap(&mut a, &mut z);
                    }
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(uv_line(a, z));
                }
                assert_eq!(check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(), 0);
                let eu = eus[0];
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(uv_line([u1, v1], [u1, v0]));
                assert!(check_loop(&k, &mut b, &surface, l, 1e-5, None).is_err());
            }
            assert!(
                mixed_seams > 0,
                "profile {start:?} -> {end:?}: no mixed seam"
            );
        }
    }

    // Both CheckLoop fixes on one junction: a seam edge use keeps its exact UV trim on
    // the far sheet (WR-440 lifts its projected neighbours) and is displaced in V by a
    // 3D gap that only the widened shared vertices cover (WR-381). Together they close
    // the loop; with the vertices at their own tolerances the same 3D gap is still
    // closure 3.
    #[test]
    fn issue_476_and_530_fixes_combine_on_a_mixed_seam_gap() {
        use crate::topology::VertexId;
        let mut k = Kernel::default();
        let mut b = crate::topology::brep::p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT)
            .unwrap();
        crate::primitive::primitive_creation::p1::analytic_rotational_sweep(
            &mut k,
            &mut b,
            &line3([2.0, 0.0, 0.0], [2.0, 0.0, 3.0]),
            Vec3::ZERO,
            Vec3::Z,
        )
        .unwrap();
        let own_tolerances: Vec<f64> = (0..b.vertices().len())
            .map(|i| b.vertex(VertexId::from_index(i as u32)).unwrap().tolerance)
            .collect();
        assert!(own_tolerances.iter().all(|&t| t < 1e-4));
        let set_vertex_tolerances = |b: &mut Brep, widened: bool| {
            for (i, &own) in own_tolerances.iter().enumerate() {
                b.vertex_mut(VertexId::from_index(i as u32))
                    .unwrap()
                    .tolerance = if widened { 0.01 } else { own };
            }
        };
        set_vertex_tolerances(&mut b, true);
        let loops: Vec<_> = b.loops().iter().map(|(id, _)| id).collect();
        let mut checked = 0;
        for l in loops {
            let surface = b
                .face(b.loop_(l).unwrap().face)
                .unwrap()
                .surface
                .clone()
                .unwrap();
            let Some(eu) = loop_edgeuses(&b, l).unwrap().into_iter().find(|&eu| {
                let (a, z) = edge_uv_ends(&k, &mut b, eu).unwrap();
                a.y != z.y
            }) else {
                continue;
            };
            let (mut a, mut z) = edge_uv_ends(&k, &mut b, eu).unwrap();
            a.x = surface.natural_uv_domain_if_built().max().x;
            z.x = a.x;
            if eu1::orientation(&b, eu).unwrap() == OrientType::Opposite {
                core::mem::swap(&mut a, &mut z);
            }
            a.y += 0.001;
            z.y += 0.001;
            b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(uv_line([a.x, a.y], [z.x, z.y]));
            assert_eq!(
                check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(),
                0,
                "widened vertices cover the 3D gap"
            );
            set_vertex_tolerances(&mut b, false);
            assert_eq!(
                check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(),
                3,
                "own vertex tolerances: the 3D gap is reported"
            );
            set_vertex_tolerances(&mut b, true);
            checked += 1;
        }
        assert!(checked > 0);
    }

    #[test]
    fn min_and_type() {
        assert_eq!(min(1.0, 2.0), 1.0);
        assert_eq!(min(2.0, 1.0), 1.0);
        assert_eq!(class_type(), 12225);
    }

    #[test]
    fn iso_curves() {
        let k = &Kernel::default();
        let c = uv_line([0.25, 0.0], [0.25, 1.0]);
        assert_eq!(is_iso_curve(k, &c).unwrap(), Some((SurfParamType::U, 0.25)));
        assert!(is_iso_curve_at(&c, SurfParamType::U, 0.25, 1e-6).unwrap());
        assert!(!is_iso_curve_at(&c, SurfParamType::V, 0.25, 1e-6).unwrap());
        let d = uv_line([0.0, 0.0], [1.0, 1.0]);
        assert_eq!(is_iso_curve(k, &d).unwrap(), None);
    }

    #[test]
    fn mirror_reflects_coordinate() {
        let k = Kernel::default();
        let mut c = uv_line([0.0, 0.1], [0.0, 0.9]);
        mirror_curve(&k, &mut c, SurfParamType::U, 0.0, 1.0, 0.0).unwrap();
        let e = c.ends(&k).unwrap();
        assert!((e.start.x - 1.0).abs() < 1e-15);
        assert!((e.end.y - 0.9).abs() < 1e-15);
    }

    #[test]
    fn mirror_rational_keeps_euclidean_control_points() {
        let k = Kernel::default();
        for side in [SurfParamType::U, SurfParamType::V] {
            for (low, high) in [(0.0, 2.0), (-1.5, 0.75)] {
                let mut fixture = mirror_rational_fixture_curve();
                assert_mirror_rational(&k, &mut fixture, side, low, high);
                assert_mirror_rational_analytic(&k, side, low, high);
            }
        }
    }

    #[test]
    fn mirror_rational_middle_point_closed_form() {
        // Canonical middle x is 0.5/w (w = 1/sqrt(2)), so reflecting about x = 1 gives
        // 2 - 0.5/w = 2 - sqrt(2)/2 and y stays 0.5/w = sqrt(2)/2. Upstream's second
        // division by w gave (2 - 0.5/w)/w = 1.828... and 0.5/w^2 = 1 (WR-98).
        let k = Kernel::default();
        let mut c = mirror_rational_fixture_curve();
        mirror_curve(&k, &mut c, SurfParamType::U, 0.0, 2.0, 0.0).unwrap();
        let after = bspline_of(&c).unwrap().canonical().unwrap();
        assert_close(
            after.control_points[1].x,
            2.0 - core::f64::consts::FRAC_1_SQRT_2,
            "middle x",
        );
        assert_close(
            after.control_points[1].y,
            core::f64::consts::FRAC_1_SQRT_2,
            "middle y",
        );
    }

    #[test]
    fn mirror_rational_twice_is_the_identity() {
        let k = Kernel::default();
        let mut c = mirror_rational_fixture_curve();
        let ts = [0.0, 0.25, 0.5, 0.75, 1.0];
        let original: Vec<Point3> = ts
            .iter()
            .map(|&t| c.evaluate_point(&k, t).unwrap())
            .collect();
        for _ in 0..2 {
            mirror_curve(&k, &mut c, SurfParamType::U, -1.5, 0.75, 0.0).unwrap();
        }
        for (&t, want) in ts.iter().zip(&original) {
            let got = c.evaluate_point(&k, t).unwrap();
            for i in 0..3 {
                assert_close(
                    got.component(i),
                    want.component(i),
                    &format!("t={t} component {i}"),
                );
            }
        }
    }

    #[test]
    fn mirror_non_rational_reflects_control_points() {
        let k = Kernel::default();
        // V about [-0.5, 1.5]: v' = 1.5 - (v + 0.5) = 1 - v.
        let mut a = uv_line([0.1, 0.2], [0.9, 0.8]);
        let knots = bspline_of(&a).unwrap().canonical().unwrap().knots;
        mirror_curve(&k, &mut a, SurfParamType::V, -0.5, 1.5, 0.0).unwrap();
        let ca = bspline_of(&a).unwrap().canonical().unwrap();
        assert!(ca.weights.is_empty());
        assert_eq!(ca.knots, knots);
        let want = [[0.1, 0.8], [0.9, 0.2]];
        assert_eq!(ca.control_points.len(), want.len());
        for (index, (got, want)) in ca.control_points.iter().zip(want).enumerate() {
            for (i, w) in want.into_iter().enumerate() {
                assert_close(got.component(i), w, &format!("line point {index} [{i}]"));
            }
        }

        // A rational curve whose weights are all 1: U about [0, 2], u' = 2 - u.
        // `N_Iges126Crv` makes a curve non-rational when every weight is equal, so it
        // comes back non-rational.
        let pw = vec![
            CPoint::new(0.1, 0.2, NOZ, 1.0),
            CPoint::new(0.9, 0.8, NOZ, 1.0),
        ];
        let nl = NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let mut c = Curve::from(BSplineCurve::from_nurb(nl, 2, false));
        mirror_curve(&k, &mut c, SurfParamType::U, 0.0, 2.0, 0.0).unwrap();
        let cc = bspline_of(&c).unwrap().canonical().unwrap();
        assert!(cc.weights.is_empty());
        let want = [[1.9, 0.2], [1.1, 0.8]];
        assert_eq!(cc.control_points.len(), want.len());
        for (index, (got, want)) in cc.control_points.iter().zip(want).enumerate() {
            for (i, w) in want.into_iter().enumerate() {
                assert_close(
                    got.component(i),
                    w,
                    &format!("unit-weight point {index} [{i}]"),
                );
            }
        }
    }

    /// #16998 review: a closed curve through a touching vertex is not collapsed, so both
    /// its ends stay candidates there and the turn-order rule picks between them. A
    /// 4 x 4 square and, inside it, a closed counterclockwise triangle (one degree-1
    /// curve `(0,0) -> (2,1) -> (1,2) -> (0,0)`) touching its corner (0, 0). Arriving at
    /// the corner along the square's left side, the next ray counterclockwise is the
    /// triangle's end, so the triangle runs backwards (clockwise, a hole touching the
    /// outline) and the loop goes on to the square's bottom side: one loop of five.
    /// Excluding the closed curve's end (a guard on its end points alone) ran it
    /// forwards, `Same`, in all 96 of these orders. Every order whose first curve is not
    /// the triangle is checked against main's result (the triangle first starts its own
    /// loop).
    #[test]
    fn closed_curve_at_the_vertex_keeps_the_turn_order() {
        let k = Kernel::default();
        let tri = [
            [0.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 2.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let pw = tri
            .iter()
            .map(|p| CPoint::new(p[0], p[1], p[2], NOW))
            .collect();
        let nl = NlCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0]).unwrap();
        let cs = [
            line3([0.0, 0.0, 0.0], [4.0, 0.0, 0.0]),
            line3([4.0, 0.0, 0.0], [4.0, 4.0, 0.0]),
            line3([4.0, 4.0, 0.0], [0.0, 4.0, 0.0]),
            line3([0.0, 4.0, 0.0], [0.0, 0.0, 0.0]),
            Curve::from(BSplineCurve::from_nurb(nl, 3, false)),
        ];
        let mut orders = vec![vec![]];
        for _ in 0..5 {
            let mut next = Vec::new();
            for o in &orders {
                for i in 0..5usize {
                    if !o.contains(&i) {
                        let mut v: Vec<usize> = o.clone();
                        v.push(i);
                        next.push(v);
                    }
                }
            }
            orders = next;
        }
        let mut checked = 0;
        for o in orders.iter().filter(|o| o[0] != 4) {
            let input: Vec<Curve> = o.iter().map(|&i| cs[i].clone()).collect();
            let r = order_curves_into_loops(&k, &input, 1e-6).unwrap();
            assert!(r.status().is_ok(), "order {o:?}");
            assert_eq!(r.loop_counts, vec![5], "order {o:?}");
            let seq: Vec<usize> = r.ordered.iter().map(|&i| o[i]).collect();
            let want: Vec<usize> = (0..5).map(|n| (o[0] + n) % 5).collect();
            assert_eq!(seq, want, "order {o:?}");
            for (&c, &orient) in seq.iter().zip(&r.orients) {
                let expect = if c == 4 {
                    OrientType::Opposite
                } else {
                    OrientType::Same
                };
                assert_eq!(orient, expect, "order {o:?}, curve {c}");
            }
            checked += 1;
        }
        assert_eq!(checked, 96);
    }

    /// #17033: the partial cone profile with a top line shorter than the tolerance. Its
    /// side, top and axis ends all meet at the top vertex; going on round that vertex
    /// must run the collapsed top line forwards (from its start), not backwards from its
    /// end. Backwards, the profile face made the sweep report the axis inside the face
    /// (1025) instead of the degenerate swept face (1007, UB-215).
    #[test]
    fn issue_17033_collapsed_curve_at_the_vertex_runs_forwards() {
        let k = Kernel::default();
        for top in [1e-9, 1e-7, 9.9e-7] {
            // as `create_partial_cone` builds it: side, base, axis, top
            let cs = vec![
                line3([1.0, 0.0, 0.0], [top, 0.0, 1.0]),
                line3([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                line3([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                line3([top, 0.0, 1.0], [0.0, 0.0, 1.0]),
            ];
            for tol in [1e-6, 1e-5] {
                let r = order_curves_into_loops(&k, &cs, tol).unwrap();
                assert!(r.status().is_ok(), "top {top}, tol {tol}");
                assert_eq!(r.loop_counts, vec![4], "top {top}, tol {tol}");
                assert_eq!(r.ordered, vec![0, 3, 2, 1], "top {top}, tol {tol}");
                assert_eq!(
                    r.orients,
                    vec![
                        OrientType::Same,
                        OrientType::Same,
                        OrientType::Opposite,
                        OrientType::Same
                    ],
                    "top {top}, tol {tol}"
                );
            }
            let mut kk = Kernel::default();
            let e = crate::primitive::api_primitives::create_partial_cone(
                &mut kk,
                Point3::new(0.0, 0.0, 0.0),
                1.0,
                top,
                1.0,
                0.0,
                90.0,
            )
            .unwrap_err();
            // the goldens record this refusal as 1007 (`SolidError::InvalidInput`), as
            // upstream's degenerate swept face; run backwards it was 1025, axis inside face
            assert!(
                matches!(e, SolidError::InvalidInput { .. })
                    && e.to_string().contains("degenerates to a curve or point"),
                "top {top}: {e}"
            );
        }
    }

    /// #25850: a closed loop with ~1 um diagonal corner steps (shorter than `tol_3d`) whose
    /// outward step bends past the continuation's leaving angle. Before, `next_round_the_vertex`
    /// jumped from the arriving curve directly to the continuation at the step's far end,
    /// leaving the step orphaned as a collinear single-curve loop (`LoopWithoutNormal`).
    /// Every cyclic rotation (including starting on the short step), reversed short-step
    /// orientation, a chain of two consecutive sub-tolerance steps, and two loops touching at a
    /// corner with a sub-tolerance step on one loop must all order into valid closed loops.
    #[test]
    fn issue_25850_outward_sub_tolerance_step_stays_in_loop_for_any_order_and_orientation() {
        let k = Kernel::default();
        let tol = 1e-5;
        let pi = std::f64::consts::PI;
        let half_pi = std::f64::consts::FRAC_PI_2;
        let dy = 2.1739e-7;
        let pts = [
            [490.8, -pi, 0.0],
            [490.8, -half_pi, 0.0],
            [490.55, -half_pi, 0.0],
            [490.549_999, -half_pi + dy, 0.0],
            [0.250_001, -half_pi + dy, 0.0],
            [0.25, -half_pi, 0.0],
            [0.0, -half_pi, 0.0],
            [0.0, -pi, 0.0],
        ];
        let base: Vec<Curve> = (0..pts.len())
            .map(|i| line3(pts[i], pts[(i + 1) % pts.len()]))
            .collect();

        // Every cyclic starting rotation (including starting on either 1 um step) and both
        // forward and reversed orientations of the two 1 um steps close as one 8-curve loop.
        for flip_steps in [false, true] {
            let mut cs = base.clone();
            if flip_steps {
                cs[2] = line3(pts[3], pts[2]);
                cs[4] = line3(pts[5], pts[4]);
            }
            for rot in 0..cs.len() {
                let rotated: Vec<Curve> = (0..cs.len())
                    .map(|i| cs[(i + rot) % cs.len()].clone())
                    .collect();
                let r = order_curves_into_loops(&k, &rotated, tol).unwrap();
                assert!(r.status().is_ok(), "flip={flip_steps} rot={rot}");
                assert_eq!(r.loop_counts, vec![8], "flip={flip_steps} rot={rot}");
                assert!((r.plane_normal.z.abs() - 1.0).abs() < 1e-12);
            }
        }

        // A chain of two consecutive sub-tolerance outward steps stays in one loop.
        let chain_pts = [
            [10.0, 0.0, 0.0],
            [10.0, 1.0, 0.0],
            [5.0, 1.0, 0.0],
            [4.999_999, 1.0 + 3e-7, 0.0],
            [4.999_998, 1.0 + 5e-7, 0.0],
            [0.0, 1.0 + 5e-7, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let chain: Vec<Curve> = (0..chain_pts.len())
            .map(|i| line3(chain_pts[i], chain_pts[(i + 1) % chain_pts.len()]))
            .collect();
        for rot in 0..chain.len() {
            let rotated: Vec<Curve> = (0..chain.len())
                .map(|i| chain[(i + rot) % chain.len()].clone())
                .collect();
            let r = order_curves_into_loops(&k, &rotated, tol).unwrap();
            assert!(r.status().is_ok(), "chain rot={rot}");
            assert_eq!(r.loop_counts, vec![7], "chain rot={rot}");
        }

        // Two squares touching at the origin where the second square has a 1 um step leaving
        // from the shared corner still close as two disjoint loops (4 edges and 5 edges).
        let touching = vec![
            line3([-10.0, -10.0, 0.0], [0.0, -10.0, 0.0]),
            line3([0.0, -10.0, 0.0], [0.0, 0.0, 0.0]),
            line3([0.0, 0.0, 0.0], [-10.0, 0.0, 0.0]),
            line3([-10.0, 0.0, 0.0], [-10.0, -10.0, 0.0]),
            line3([0.0, 0.0, 0.0], [1e-6, 2e-7, 0.0]),
            line3([1e-6, 2e-7, 0.0], [10.0, 2e-7, 0.0]),
            line3([10.0, 2e-7, 0.0], [10.0, 10.0, 0.0]),
            line3([10.0, 10.0, 0.0], [0.0, 10.0, 0.0]),
            line3([0.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        let r = order_curves_into_loops(&k, &touching, tol).unwrap();
        assert!(r.status().is_ok());
        let mut counts = r.loop_counts.clone();
        counts.sort_unstable();
        assert_eq!(counts, vec![4, 5], "counts={:?}", r.loop_counts);
    }

    #[test]
    fn square_orders_into_one_loop() {
        let k = Kernel::default();
        let cs = vec![
            line3([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            line3([1.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            line3([1.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            line3([0.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        let r = order_curves_into_loops(&k, &cs, 1e-6).unwrap();
        assert!(r.status().is_ok());
        assert_eq!(r.loop_counts, vec![4]);
        assert_eq!(r.ordered, vec![0, 1, 2, 3]);
        assert_eq!(
            r.orients,
            vec![
                OrientType::Same,
                OrientType::Opposite,
                OrientType::Same,
                OrientType::Same
            ]
        );
        assert!((r.plane_normal.z.abs() - 1.0).abs() < 1e-12);

        let mut ordered = r.ordered.clone();
        let mut counts = r.loop_counts.clone();
        let mut orients = r.orients.clone();
        let mut n = r.plane_normal;
        let outer = find_outer_loops(
            &k,
            &cs,
            &mut ordered,
            &mut counts,
            &mut orients,
            &mut n,
            1e-6,
        )
        .unwrap();
        assert_eq!(outer, vec![1]);
        assert_eq!(counts, vec![4]);
    }

    #[test]
    fn open_curves_are_reported() {
        let k = Kernel::default();
        let cs = vec![line3([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])];
        let r = order_curves_into_loops(&k, &cs, 1e-6);
        // a single open line: its loop normal does not unitize
        assert!(r.is_err() || r.unwrap().status().is_err());
    }

    /// WR-97: a curve without NURB, whose `GetCanonical` fails, is an error, not an iso
    /// curve as upstream counts it.
    #[test]
    fn wr97_nurb_less_bspline_curve_is_an_error() {
        for empty in [
            Curve::from(BSplineCurve::new(2)),
            Curve::from(BSplineCurve::default()),
        ] {
            for side in [SurfParamType::U, SurfParamType::V] {
                for (low, tol_2d) in [(0.0, 0.0), (-12.5, 1e-6), (360.0, 1e-3)] {
                    let err = is_iso_curve_at(&empty, side, low, tol_2d)
                        .expect_err("a failing GetCanonical must propagate (WR-97)");
                    assert_eq!(err.sm_status(), Some(crate::error::SM_ERR));
                }
            }
        }
    }

    #[test]
    fn wr97_valid_iso_non_iso_and_non_bspline_curves_unchanged() {
        let k = Kernel::default();

        let iso_u = uv_line([0.25, -1.0], [0.25, 2.0]);
        let diag = uv_line([0.0, 0.0], [1.0, 1.0]);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let rational_iso_v = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(0.0, -0.5, NOZ, 1.0),
                    CPoint::new(w * 0.5, w * -0.5, NOZ, w),
                    CPoint::new(1.0, -0.5, NOZ, 1.0),
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        // Endpoints share v = 0, while the middle Euclidean control point has v = 0.5 / w.
        let bent_v = mirror_rational_fixture_curve();

        for (curve, side, low, tol_2d, want) in [
            (&iso_u, SurfParamType::U, 0.25, 1e-6, true),
            (&iso_u, SurfParamType::U, 0.25 + 5e-7, 1e-6, true),
            (&iso_u, SurfParamType::U, 0.25 + 2e-6, 1e-6, false),
            (&iso_u, SurfParamType::V, 0.25, 1e-6, false),
            (&diag, SurfParamType::U, 0.5, 1e-6, false),
            (&rational_iso_v, SurfParamType::V, -0.5, 1e-12, true),
            (&rational_iso_v, SurfParamType::U, -0.5, 1e-6, false),
            (&bent_v, SurfParamType::V, 0.0, 1e-6, false),
        ] {
            assert_eq!(is_iso_curve_at(curve, side, low, tol_2d), Ok(want));
        }

        assert_eq!(is_iso_curve(&k, &iso_u), Ok(Some((SurfParamType::U, 0.25))));
        assert_eq!(
            is_iso_curve(&k, &rational_iso_v),
            Ok(Some((SurfParamType::V, -0.5)))
        );
        assert_eq!(is_iso_curve(&k, &diag), Ok(None));
        assert_eq!(is_iso_curve(&k, &bent_v), Ok(None));

        // A curve kind that is not an SmBSplineCurve is InvalidInput.
        let non_bspline = Curve::new(CurveKind::Conic(crate::curve::conic::Conic::default()));
        assert!(matches!(
            is_iso_curve_at(&non_bspline, SurfParamType::U, 0.0, 1e-6),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn wr97_callers_reject_nurb_less_uv_curves() {
        let mut k = Kernel::default();

        // Build a closed cylindrical face and verify `is_iso_curve`,
        // `is_iso_curve_on_seam`, and `fix_backwards_outer_loop_on_seam`.
        let mut b = crate::topology::brep::p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT)
            .unwrap();
        crate::primitive::primitive_creation::p1::analytic_rotational_sweep(
            &mut k,
            &mut b,
            &line3([2.0, 0.0, 0.0], [2.0, 0.0, 3.0]),
            Vec3::ZERO,
            Vec3::Z,
        )
        .unwrap();
        let (l, _) = b.loops().iter().next().unwrap();
        let f = b.loop_(l).unwrap().face;
        let surface = b.face(f).unwrap().surface.clone().unwrap();

        // `is_iso_curve` and `is_iso_curve_on_seam` fail at `ends()` with `SM_ERR` on
        // a NURB-less B-spline.
        let empty = Curve::from(BSplineCurve::new(2));
        assert_eq!(
            is_iso_curve(&k, &empty).unwrap_err().sm_status(),
            Some(crate::error::SM_ERR)
        );
        assert_eq!(
            is_iso_curve_on_seam(&k, &surface, &empty)
                .unwrap_err()
                .sm_status(),
            Some(crate::error::SM_ERR)
        );

        let eus = loop_edgeuses(&b, l).unwrap();
        let d = surface.natural_uv_domain_if_built();
        let (u0, u1, v0, v1) = (d.min().x, d.max().x, d.min().y, d.max().y);
        let corners = [
            ([u0, v1], [u0, v0]),
            ([u0, v0], [u1, v0]),
            ([u1, v0], [u1, v1]),
            ([u1, v1], [u0, v1]),
        ];
        let install_loop = |b: &mut Brep| {
            for (&eu, (mut a, mut z)) in eus.iter().zip(corners) {
                if eu1::orientation(b, eu).unwrap() == OrientType::Opposite {
                    core::mem::swap(&mut a, &mut z);
                }
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(uv_line(a, z));
            }
        };

        // 1. Misplaced seam iso-curve on `eus[0]` (`u1` instead of `u0`) is mirrored.
        install_loop(&mut b);
        let eu0 = eus[0];
        let (mut s0, mut e0) = ([u1, v1], [u1, v0]);
        if eu1::orientation(&b, eu0).unwrap() == OrientType::Opposite {
            core::mem::swap(&mut s0, &mut e0);
        }
        b.edgeuse_mut(eu0).unwrap().uv_trim_curve = Some(uv_line(s0, e0));
        assert!(fix_backwards_outer_loop_on_seam(&k, &mut b, f).unwrap());
        assert_eq!(check_loop(&k, &mut b, &surface, l, 1e-5, None).unwrap(), 0);

        // 2. Bowed curve with endpoints on `u1` reaches `is_iso_curve_at`
        // and is not mirrored because its interior control point leaves the seam.
        install_loop(&mut b);
        let bowed = Curve::from(BSplineCurve::from_nurb(
            NlCurve::new(
                vec![
                    CPoint::new(s0[0], s0[1], NOZ, NOW),
                    CPoint::new(0.5 * (u0 + u1), 0.5 * (v0 + v1), NOZ, NOW),
                    CPoint::new(e0[0], e0[1], NOZ, NOW),
                ],
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        ));
        b.edgeuse_mut(eu0).unwrap().uv_trim_curve = Some(bowed);
        assert!(!fix_backwards_outer_loop_on_seam(&k, &mut b, f).unwrap());

        // 3. NURB-less UV trim curve on `eu0` returns `SM_ERR`.
        b.edgeuse_mut(eu0).unwrap().uv_trim_curve = Some(Curve::from(BSplineCurve::new(2)));
        assert_eq!(
            fix_backwards_outer_loop_on_seam(&k, &mut b, f)
                .unwrap_err()
                .sm_status(),
            Some(crate::error::SM_ERR)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
