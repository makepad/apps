
    use super::*;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::topology::{
        Edge, Edgeuse, EdgeuseId, EdgeuseOwner, Region, Shell, Vertex, Vertexuse, VertexuseOwner,
    };

    #[test]
    fn an_exact_pole_can_lie_away_from_the_axis_origin() {
        let axis = Vec3::new(-1.0, 1.0, 0.0).unitize().unwrap();
        let origin = Point3::new(4.0, 1.0, 0.0);
        assert!(point_is_exactly_on_axis(
            Point3::new(5.0, 0.0, 0.0),
            origin,
            axis,
        ));
        assert!(!point_is_exactly_on_axis(
            Point3::new(5.0, f64::EPSILON, 0.0),
            origin,
            axis,
        ));
        let tiny_offset = Point3::new(5.0, 0.0, 1e-300);
        assert!(point_is_exactly_on_axis(tiny_offset, tiny_offset, axis));
    }

    /// A wire edge on the segment `a` -> `b` (parameters `[0, 1]`), as
    /// `MakeShellVertex` + `MakeWireEdgeVertex` link it.
    fn wire(a: Point3, c: Point3) -> (Brep, EdgeId) {
        let line = Line::create_line_segment(3, a, c, None).unwrap();
        wire_on(Curve::from(line), a, c, Extent1d::from_min_max(0.0, 1.0))
    }

    /// A wire edge from `a` to `c` on `curve` over `interval`.
    fn wire_on(curve: Curve, a: Point3, c: Point3, interval: Extent1d) -> (Brep, EdgeId) {
        let mut br = Brep::new();
        let r = br
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let s = br
            .add_shell_record(Shell {
                faces: Vec::new(),
                region: Some(r),
                ..Shell::default()
            })
            .unwrap();
        let v0 = br
            .add_vertex_record(Vertex {
                point: a,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        let v1 = br
            .add_vertex_record(Vertex {
                point: c,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        let e = br
            .add_edge_record(Edge {
                vertices: [v0, v1],
                edgeuses: vec![EdgeuseId::from_index(0), EdgeuseId::from_index(1)],
                interval,
                tolerance: 1e-6,
                curve: Some(curve),
            })
            .unwrap();
        for (i, v) in [v0, v1].into_iter().enumerate() {
            let eu = EdgeuseId::from_index(i as u32);
            let vu = br
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v),
                    owner: VertexuseOwner::Edgeuse(Some(eu)),
                    ..Vertexuse::default()
                })
                .unwrap();
            br.add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Shell(Some(s)),
                vertexuse: Some(vu),
                orientation: if i == 0 {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                },
                ..Edgeuse::default()
            })
            .unwrap();
        }
        (br, e)
    }

    fn z_sweep(angle: f64) -> RotationalSweepGeometry {
        let mut g = RotationalSweepGeometry::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0), angle, 1e-6);
        g.base.set_make_analytics(false);
        g
    }

    #[test]
    fn constructor_unitizes_axis_and_copies() {
        let g = RotationalSweepGeometry::new(Vec3::X, Vec3::new(0.0, 3.0, 0.0), 90.0, 1e-3);
        assert_eq!(g.axis(), Vec3::Y);
        let z = RotationalSweepGeometry::new(Vec3::X, Vec3::ZERO, 90.0, 1e-3);
        assert_eq!(z.axis(), Vec3::Z);
        let mut h = g;
        h.base.set_make_analytics(false);
        let c = h.copy();
        assert_eq!(c, h);
    }

    #[test]
    fn sweep_closed() {
        let g = z_sweep(90.0);
        assert!(!g.is_sweep_closed(1).unwrap());
        assert!(g.is_sweep_closed(4).unwrap());
        assert!(g.is_sweep_closed(5).is_err());
        assert!(z_sweep(360.0).is_sweep_closed(1).unwrap());
    }

    #[test]
    fn coord_systems() {
        let g = z_sweep(90.0);
        assert!(g.start_coord_system(Vec3::new(0.0, 0.0, 5.0)).is_err());
        let cs = g.start_coord_system(Vec3::new(2.0, 0.0, 1.0)).unwrap();
        assert_eq!(cs.origin(), Vec3::new(2.0, 0.0, 1.0));
        let end = g.end_coord_system(Vec3::new(2.0, 0.0, 1.0)).unwrap();
        assert!((end.origin() - Vec3::new(0.0, 2.0, 1.0)).length() < 1e-12);
        let t = g.sweep_transform();
        assert!((t.transform_point(Vec3::X) - Vec3::Y).length() < 1e-12);
        let full = z_sweep(360.0).sweep_transform();
        assert_eq!(full.transform_point(Vec3::X), Vec3::X);
    }

    #[test]
    fn vertex_sweeps() {
        let k = &Kernel::default();
        let (b, e) = wire(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
        let g = z_sweep(90.0);
        let [v0, v1] = b.edge(e).unwrap().vertices;
        let (arc, tol) = g.vertex_sweep_higher(&b, v0).unwrap().unwrap();
        assert_eq!(tol, 1e-6);
        let end = arc.evaluate_point(k, arc.natural_interval().max()).unwrap();
        assert!((end - Vec3::Y).length() < 1e-12);
        assert!(g.vertex_sweep_higher(&b, v1).unwrap().is_none());
        let (p, _) = g.vertex_sweep_same(&b, v0).unwrap();
        assert!((p - Vec3::Y).length() < 1e-12);
        // a vertex on the axis does not move
        assert!(g.vertex_sweep_same(&b, v1).is_err());
    }

    /// Lazy lines (`Line::from_points`, no NURB yet, as upstream's two-point `SmLine`) as
    /// swept edges, with the default kernel and every fix on:
    /// - turned a full turn about Z from the axis, `(0, 0, 0)`–`(1, 0, 0)` makes the planar
    ///   surface of an eager line (`create_line_segment`) the same, point for point: the
    ///   square `S(u, v) = (2.2 v − 1.1, 2.2 u − 1.1, 0)` holding the unit disc
    ///   (`create_rot_srf`), trimmed by its one trim curve, the unit circle in `z = 0`;
    /// - swept along `(0, 0, 2)` (translational), `(0, 0, 0)`–`(1, 0, 0)` is the rectangle
    ///   with corners `(0, 0, 0)`, `(1, 0, 0)`, `(0, 0, 2)`, `(1, 0, 2)`.
    ///
    /// Upstream hands the line itself to `CreateSurfOfRevolution` / `CreateLinearSweep`,
    /// whose `GetOrCreateGwNurbPointer` runs the line's own `MakeNurb`.
    #[test]
    fn lazy_line_edges_sweep() {
        for fixes in [
            crate::kernel::UpstreamFixes::default(),
            crate::kernel::UpstreamFixes::all(),
        ] {
            let k = Kernel {
                fixes,
                ..Kernel::default()
            };
            let lazy = || {
                let l = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), 3);
                assert!(l.base().gw_nurb().is_none());
                Curve::from(l)
            };
            let unit = Extent1d::from_min_max(0.0, 1.0);

            let disc_of = |c: Curve| {
                let (b, e) = wire_on(c, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), unit);
                let s = z_sweep(360.0).edge_sweep_higher(&k, &b, e).unwrap();
                // the face's one trim curve is the unit circle in z = 0
                assert_eq!(s.trim_curves.len(), 1);
                let rim = &s.trim_curves[0];
                let ivl = rim.natural_interval();
                for f in [0.0, 0.2, 0.45, 0.7, 1.0] {
                    let p = rim.evaluate_point(&k, ivl.evaluate(f)).unwrap();
                    assert!(
                        p.z.abs() <= 1e-12 && (det::hypot(p.x, p.y) - 1.0).abs() <= 1e-12,
                        "rim {p:?}"
                    );
                }
                s.surface.unwrap()
            };
            let disc = disc_of(lazy());
            let eager = disc_of(Curve::from(
                Line::create_line_segment(3, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), None).unwrap(),
            ));
            assert_eq!(disc.type_code(), eager.type_code());
            let dom = disc.natural_uv_domain_with_nurb(&k).unwrap();
            assert_eq!(dom, eager.natural_uv_domain_with_nurb(&k).unwrap());
            for (fu, fv) in [(0.0, 0.0), (0.3, 0.6), (1.0, 1.0), (0.5, 0.25)] {
                let uv = dom.evaluate(fu, fv);
                let p = disc.evaluate_point(&k, uv).unwrap();
                assert_eq!(p, eager.evaluate_point(&k, uv).unwrap());
                let want = Vec3::new(2.2 * uv.y - 1.1, 2.2 * uv.x - 1.1, 0.0);
                assert!((p - want).length() <= 1e-12, "{uv:?}: {p:?}, want {want:?}");
            }

            let (b, e) = wire_on(lazy(), Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), unit);
            let mut t = crate::sweep::trans_sweep_geometry::TranslationalSweepGeometry::new(
                Vec3::new(0.0, 0.0, 2.0),
            );
            t.base.make_analytics = false;
            let s = t.edge_sweep_higher(&k, &b, e).unwrap();
            let dom = s.surface.natural_uv_domain_with_nurb(&k).unwrap();
            let want = [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::new(1.0, 0.0, 2.0),
            ];
            for (fu, fv) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let p = s.surface.evaluate_point(&k, dom.evaluate(fu, fv)).unwrap();
                assert!(want.iter().any(|w| (p - *w).length() <= 1e-12), "{p:?}");
            }
        }
    }

    #[test]
    fn edge_sweeps() {
        let k = Kernel::default();
        // a slanted line: a cone
        let (b, e) = wire(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 1.0));
        let g = z_sweep(90.0);
        let s = g.edge_sweep_higher(&k, &b, e).unwrap();
        assert!(s.surface.is_some());
        assert_eq!(s.trim_curves.len(), 4);
        assert_eq!(s.uv_trim_curves.len(), 4);
        assert_eq!(s.start_curve, Some(0));
        assert!(s.normal.is_some());
        let (c, tol) = g.edge_sweep_same(&k, &b, e).unwrap();
        assert_eq!(tol, 1e-6);
        let p = c.evaluate_point(&k, c.natural_interval().min()).unwrap();
        assert!((p - Vec3::Y).length() < 1e-12);

        // a line perpendicular to the axis from the axis, full turn: a disc
        let (b, e) = wire(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        let s = z_sweep(360.0).edge_sweep_higher(&k, &b, e).unwrap();
        assert!(s.uv_trim_curves.is_empty());
        assert_eq!(s.trim_curves.len(), 1);
        assert_eq!(s.start_curve, None);

        // a line on the axis
        let (b, e) = wire(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0));
        let s = g.edge_sweep_higher(&k, &b, e).unwrap();
        assert!(s.surface.is_none());
        assert_eq!(s.face_tol, -1.0);
    }

    /// A line whose end lies within `eps` of the axis is revolved from that end moved
    /// onto the axis (tangency-labs/solidcraft#24712), but not when the move would take
    /// the end further than `eps` from its vertex: the edge, its curve's end 0.92 `eps`
    /// from its vertex, still sweeps, and is not refused as ending 1.2 `eps` off it.
    #[test]
    fn a_line_end_moved_onto_the_axis_stays_at_its_vertex() {
        let k = Kernel::default();
        let g = z_sweep(90.0);
        // the sweep's `eps`: the larger of its own and the B-rep's tolerance
        let eps = crate::geom::tol::ZONE_TOL_3D.max(g.eps());
        let (vertex, end) = (Vec3::new(0.8 * eps, 0.0, 0.0), Vec3::new(2.0, 0.0, 1.0));
        let curve_start = Vec3::new(0.6 * eps, 0.0, 0.9 * eps);
        assert!((curve_start - vertex).length() < eps);
        let line = Line::create_line_segment(3, curve_start, end, None).unwrap();
        let unit = Extent1d::from_min_max(0.0, 1.0);
        let (b, e) = wire_on(Curve::from(line), vertex, end, unit);
        let s = g.edge_sweep_higher(&k, &b, e).unwrap();
        assert!(s.surface.is_some());
    }

    /// Every line and circular arc swept a part turn is its analytic surface, never
    /// inside out, laid out so that its boundary makes the loop the B-spline surface of
    /// revolution (`make_analytics` off) makes (tangency-labs/solidcraft#14425).
    #[test]
    fn analytic_revolutions_keep_the_b_spline_loop() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        let arc = |centre: Point3, x: Vec3, y: Vec3, r: f64, start: f64, end: f64| {
            let c = BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::new(centre, x, y),
                r,
                start,
                end,
                NurbCircleParam::Quadratic,
            )
            .unwrap();
            let ivl = c.natural_interval();
            let (a, b) = (
                c.evaluate_point(ivl.min()).unwrap(),
                c.evaluate_point(ivl.max()).unwrap(),
            );
            wire_on(Curve::from(c), a, b, ivl)
        };
        let cases = [
            (
                "cylinder",
                wire(Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 3.0)),
            ),
            (
                "cone",
                wire(Vec3::new(2.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0)),
            ),
            ("drill point", wire(Vec3::new(1.0, 0.0, 1.0), Vec3::ZERO)),
            (
                "sphere",
                arc(Vec3::ZERO, -Vec3::Z, Vec3::X, 3.0, 0.0, 180.0),
            ),
            ("dome", arc(Vec3::ZERO, Vec3::X, Vec3::Z, 2.0, 0.0, 90.0)),
            (
                "torus",
                arc(Vec3::new(5.0, 0.0, 0.0), Vec3::X, Vec3::Z, 1.5, 0.0, 360.0),
            ),
            // a full minor circle from the bottom (the partial torus's)
            (
                "minor circle from the bottom",
                arc(Vec3::new(5.0, 0.0, 0.0), -Vec3::Z, Vec3::X, 1.5, 0.0, 360.0),
            ),
            (
                "fillet",
                arc(Vec3::new(4.0, 0.0, 1.0), Vec3::Z, Vec3::X, 1.0, 0.0, 90.0),
            ),
            // a tube range across 0 degrees (-60..30 from X towards Z)
            (
                "fillet",
                arc(Vec3::new(4.0, 0.0, 1.0), Vec3::X, Vec3::Z, 1.0, -60.0, 30.0),
            ),
        ];
        for (name, (b, e)) in cases {
            let g = RotationalSweepGeometry::new(Vec3::ZERO, Vec3::Z, 90.0, 1e-6);
            let mut upstream = g.copy();
            upstream.base.set_make_analytics(false);
            assert!(g.copy().base.make_analytics);
            let old = upstream.edge_sweep_higher(&k, &b, e).unwrap();
            let new = g.edge_sweep_higher(&k, &b, e).unwrap();
            let surface = new.surface.as_ref().unwrap();
            let analytic = match surface.kind() {
                SurfaceKind::Cone(c) => {
                    if c.is_cylinder_class() {
                        "cylinder"
                    } else {
                        "cone"
                    }
                }
                SurfaceKind::Sphere(_) => "sphere",
                SurfaceKind::Torus(_) => "torus",
                _ => "other",
            };
            let expected = match name {
                "dome" => "sphere",
                "drill point" => "cone",
                "fillet" | "minor circle from the bottom" => "torus",
                n => n,
            };
            assert_eq!(analytic, expected, "{name}");
            let (n_new, n_old) = (new.normal.unwrap(), old.normal.unwrap());
            // #1463, #1490: never inside out (fork 9853e54)
            let inside_out = match surface.kind() {
                SurfaceKind::Cone(c) => c.inside_out(),
                SurfaceKind::Sphere(s) => s.inside_out(),
                SurfaceKind::Torus(t) => t.inside_out(),
                _ => false,
            };
            assert!(!inside_out, "{name}");
            if (n_new - n_old).length() >= 1e-12 {
                // a curve falling along the axis or round its circle is laid out as the
                // reversed curve's B-spline: the loop runs the other way round, its
                // normal the analytic surface's at the curve's other end
                assert!(
                    matches!(
                        name,
                        "cone" | "drill point" | "fillet" | "minor circle from the bottom"
                    ),
                    "{name}: {n_new:?} {n_old:?}"
                );
                assert_eq!(new.trim_curves.len(), old.trim_curves.len(), "{name}");
                assert_eq!(new.face_tol, old.face_tol, "{name}");
                continue;
            }
            // the same loop: roles, orientations, tolerances and the normal (the
            // analytic surface's, to rounding)
            assert!(
                (n_new - n_old).length() < 1e-12,
                "{name}: {n_new:?} {n_old:?}"
            );
            assert_eq!(new.trim_curves.len(), old.trim_curves.len(), "{name}");
            assert_eq!(new.uv_trim_curves.len(), old.uv_trim_curves.len(), "{name}");
            assert_eq!(new.orients, old.orients, "{name}");
            assert_eq!(
                (
                    new.start_curve,
                    new.far_end_curve,
                    new.start_vert_curve,
                    new.end_vert_curve
                ),
                (
                    old.start_curve,
                    old.far_end_curve,
                    old.start_vert_curve,
                    old.end_vert_curve
                ),
                "{name}"
            );
            assert_eq!(new.face_tol, old.face_tol, "{name}");
            // each 3D trim has the B-spline trim's ends and lies on the new surface
            for (i, (c, d)) in new.trim_curves.iter().zip(&old.trim_curves).enumerate() {
                let (ci, di) = (c.natural_interval(), d.natural_interval());
                // (a closed trim collapsed to a point still has matching ends)
                let lc = c.approximate_length(&k, &ci, 16, false).unwrap().0;
                let ld = d.approximate_length(&k, &di, 16, false).unwrap().0;
                assert!(
                    (lc - ld).abs() <= 1e-3 * ld,
                    "{name} trim {i}: length {lc} {ld}"
                );
                assert!(!c.is_degenerate(&k, 1e-6, None).unwrap(), "{name} trim {i}");
                for (t, s) in [(ci.min(), di.min()), (ci.max(), di.max())] {
                    let p = c.evaluate_point(&k, t).unwrap();
                    let q = d.evaluate_point(&k, s).unwrap();
                    assert!((p - q).length() < 1e-9, "{name} trim {i}: {p:?} {q:?}");
                }
            }
            for (c, uv) in new.trim_curves.iter().zip(&new.uv_trim_curves) {
                let (ci, ui) = (c.natural_interval(), uv.natural_interval());
                for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let p = c.evaluate_point(&k, ci.evaluate(f)).unwrap();
                    let w = uv.evaluate_point(ui.evaluate(f));
                    let q = surface
                        .evaluate_point(&k, crate::geom::vector2d::Point2::new(w.x, w.y))
                        .unwrap();
                    assert!(
                        (p - q).length() < 1e-9,
                        "{name} uv trim at {f}: {p:?} {q:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn rot_on_curve() {
        let k = Kernel::default();
        let g = z_sweep(90.0);
        let line = Curve::from(
            Line::create_line_segment(3, Vec3::new(-1.0, 0.0, 0.0), Vec3::X, None).unwrap(),
        );
        let r = g
            .check_curve_sweep(
                &k,
                &line,
                &Extent1d::from_min_max(0.0, 1.0),
                1e-6,
                Vec3::ZERO,
                Vec3::Z,
                90.0,
            )
            .unwrap();
        assert_eq!(r, SweepCheckType::RotOnCurve);
        let (b, e) = wire(Vec3::new(-1.0, 0.0, 0.0), Vec3::X);
        assert!(g.edge_sweep_higher(&k, &b, e).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
