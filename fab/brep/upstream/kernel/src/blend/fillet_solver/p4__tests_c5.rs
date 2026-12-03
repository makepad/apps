
    use super::*;
    use crate::blend::fillet_geom::p1::{
        FilletEdgeType, FilletEdgeuse, FilletGeom, FilletVertex, FilletVertexuse,
    };
    use crate::error::SM_ERR_NULL_POINTER;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::topology::{Edgeuse, Vertexuse, VertexuseOwner};

    fn line_bspline(a: Point3, b: Point3) -> BSplineCurve {
        let nurb = NurbCurve::new(
            vec![
                CPoint::new(a.x, a.y, a.z, NOW),
                CPoint::new(b.x, b.y, b.z, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        BSplineCurve::from_nurb(nurb, 3, false)
    }

    fn line(a: Point3, b: Point3) -> Curve {
        Curve::from(line_bspline(a, b))
    }

    /// A cubic-by-linear strip over `[0,1] x [0,1]`, x from 0 to 3, y from 0 to 2.
    fn strip() -> Surface {
        let net = (0..4)
            .map(|i| {
                let x = f64::from(i);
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

    /// A rail from `(0,y,0)` to `(1,y,0)` with two edge uses (same, opposite) and
    /// their vertex uses; the mate of the primary edge use holds a UV trim curve.
    /// Returns the rail and that mate.
    fn add_rail(k: &Kernel, fb: &mut FilletBrep, y: f64) -> (EdgeId, EdgeuseId) {
        let p0 = Point3::new(0.0, y, 0.0);
        let p1 = Point3::new(1.0, y, 0.0);
        let v0 = fb.brep_mut().add_vertex(p0).unwrap();
        let v1 = fb.brep_mut().add_vertex(p1).unwrap();
        fb.insert_fillet_vertex(v0, FilletVertex::new(k, None));
        fb.insert_fillet_vertex(v1, FilletVertex::new(k, None));
        let e = fb.new_fillet_edge(v0, v1, None).unwrap();
        fb.fillet_edge_mut(e)
            .unwrap()
            .set_fillet_edge_type(FilletEdgeType::Rail);
        let mut uses = Vec::new();
        for (v, o) in [(v0, OrientType::Same), (v1, OrientType::Opposite)] {
            let b = fb.brep_mut();
            let e_u = b.add_edgeuse_record(Edgeuse::default()).unwrap();
            let vu = b.add_vertexuse_record(Vertexuse::default()).unwrap();
            b.edgeuse_mut(e_u).unwrap().edge = Some(e);
            b.edgeuse_mut(e_u).unwrap().orientation = o;
            b.edgeuse_mut(e_u).unwrap().vertexuse = Some(vu);
            b.vertexuse_mut(vu).unwrap().vertex = Some(v);
            b.vertexuse_mut(vu).unwrap().owner = VertexuseOwner::Edgeuse(Some(e_u));
            b.vertex_mut(v).unwrap().vertexuses.push(vu);
            b.edge_mut(e).unwrap().edgeuses.push(e_u);
            fb.insert_fillet_edgeuse(e_u, FilletEdgeuse::default());
            fb.insert_fillet_vertexuse(vu, FilletVertexuse::new());
            uses.push(e_u);
        }
        fb.brep_mut().edge_mut(e).unwrap().curve = Some(line(p0, p1));
        let mate_eu = eu::mate(fb.brep(), uses[0]).unwrap().unwrap();
        assert_eq!(mate_eu, uses[1]);
        fb.brep_mut().edgeuse_mut(mate_eu).unwrap().uv_trim_curve =
            Some(line(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)));
        (e, mate_eu)
    }

    struct Fixture {
        k: Kernel,
        fb: FilletBrep,
        g: FilletGeomId,
        rails: [EdgeId; 2],
        mates: [EdgeuseId; 2],
        solver: FilletSolver,
        target: Brep,
        st: CalcState,
    }

    impl Fixture {
        fn new() -> Self {
            let k = Kernel::default();
            let mut fb = FilletBrep::new();
            let (r0, m0) = add_rail(&k, &mut fb, 0.0);
            let (r1, m1) = add_rail(&k, &mut fb, 1.0);
            let mut geom = FilletGeom::new(&k, None, FilletGeomType::Default).unwrap();
            geom.rails = [Some(r0), Some(r1)];
            geom.center_line_curve =
                Some(line_bspline(Point3::new(0.0, 0.5, 0.5), Point3::new(1.0, 0.5, 0.5)).into());
            geom.set_fillet_surface(Some(strip()));
            let g = fb.add_geom(geom);

            let mut target = Brep::new();
            let tv0 = target.add_vertex(Point3::new(0.0, 0.0, 0.0)).unwrap();
            let tv1 = target.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
            target.add_edge(tv0, tv1).unwrap();
            let st = CalcState::new(
                line(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0)),
                Extent1d::from_raw(0.0, 1.0),
                [Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
                [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
                [strip(), strip()],
                g,
                false,
            );
            let mut solver = FilletSolver::new(1.0e-5, 0.01, 0.01);
            solver.fillet_geoms = vec![g];
            Self {
                k,
                fb,
                g,
                rails: [r0, r1],
                mates: [m0, m1],
                solver,
                target,
                st,
            }
        }

        fn run(&mut self) -> Result<()> {
            let mut cx = Cx {
                k: &self.k,
                target: &mut self.target,
                fillets: &mut self.fb,
                solvers: GeometrySolvers::Indexed(&[]),
                error_info: None,
            };
            c5_post_process(&mut self.solver, &mut cx, &mut self.st)
        }

        fn rail_start(&self, i: usize) -> Point3 {
            let c = self
                .fb
                .brep()
                .edge(self.rails[i])
                .unwrap()
                .curve
                .as_ref()
                .unwrap();
            c.evaluate_point(&Kernel::default(), c.natural_interval().min())
                .unwrap()
        }

        fn uv_start(&self, i: usize) -> Point3 {
            let c = self
                .fb
                .brep()
                .edgeuse(self.mates[i])
                .unwrap()
                .uv_trim_curve
                .as_ref()
                .unwrap();
            c.evaluate_point(&Kernel::default(), c.natural_interval().min())
                .unwrap()
        }

        fn centre_start(&self) -> Point3 {
            let c = self.fb.geom(self.g).unwrap().center_line_curve().unwrap();
            c.evaluate_point(c.natural_interval().min()).unwrap()
        }

        fn surface_at(&self, uv: Point2) -> Point3 {
            self.fb
                .geom(self.g)
                .unwrap()
                .fillet_surface(None)
                .unwrap()
                .unwrap()
                .evaluate_point(&Kernel::default(), uv)
                .unwrap()
        }

        /// A second geometry of `geom_type` in `m_vFilletGeoms`.
        fn add_geom(&mut self, geom_type: FilletGeomType) -> FilletGeomId {
            let g = self
                .fb
                .add_geom(FilletGeom::new(&self.k, None, geom_type).unwrap());
            self.solver.fillet_geoms.push(g);
            g
        }
    }

    fn assert_close(a: Point3, b: Point3) {
        assert!((a - b).length() < 1.0e-12, "{a:?} != {b:?}");
    }

    #[test]
    fn single_geometry_without_split_or_reversal_changes_nothing() {
        let mut f = Fixture::new();
        f.run().unwrap();
        assert_close(f.rail_start(0), Point3::new(0.0, 0.0, 0.0));
        assert_close(f.rail_start(1), Point3::new(0.0, 1.0, 0.0));
        assert_close(f.uv_start(0), Point3::new(0.0, 0.0, 0.0));
        assert_close(f.centre_start(), Point3::new(0.0, 0.5, 0.5));
        assert_close(
            f.surface_at(Point2::new(0.0, 0.25)),
            Point3::new(0.0, 0.5, 0.0),
        );
        assert_eq!(f.solver.fillet_geoms.len(), 1);
    }

    #[test]
    fn reversed_trace_reverses_rails_uv_curves_centre_line_and_surface() {
        let mut f = Fixture::new();
        f.st.trace.reverse_tracing = true;
        f.run().unwrap();
        for (i, y) in [(0, 0.0), (1, 1.0)] {
            assert_close(f.rail_start(i), Point3::new(1.0, y, 0.0));
            assert_close(f.uv_start(i), Point3::new(1.0, 0.0, 0.0));
        }
        assert_close(f.centre_start(), Point3::new(1.0, 0.5, 0.5));
        assert_close(
            f.surface_at(Point2::new(0.0, 0.25)),
            Point3::new(3.0, 0.5, 0.0),
        );
    }

    #[test]
    fn reversed_trace_reverses_rails_before_the_centre_line_check() {
        let mut f = Fixture::new();
        f.st.trace.reverse_tracing = true;
        f.fb.geom_mut(f.g).unwrap().center_line_curve = None;
        let e = f.run().unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::FilletGeomWithoutCenterLine { fillet_geom: f.g })
        );
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_close(f.rail_start(0), Point3::new(1.0, 0.0, 0.0));
        assert_close(
            f.surface_at(Point2::new(0.0, 0.25)),
            Point3::new(0.0, 0.5, 0.0),
        );
    }

    #[test]
    fn reversed_trace_returns_a_failed_uv_trim_curve_creation() {
        let mut f = Fixture::new();
        f.st.trace.reverse_tracing = true;
        f.fb.brep_mut()
            .edgeuse_mut(f.mates[0])
            .unwrap()
            .uv_trim_curve = None;
        // the creation's status is passed on (fork 66b02de `SER`, WR-661; upstream
        // ignores it and fails later at NER(pUVCurve)): the edge use has no face use
        let e = f.run().unwrap_err();
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{e:?}");
        assert!(
            matches!(
                e.failure().map(|f| &f.reason),
                Some(crate::error::Reason::Topology(
                    crate::error::topology::TopologyFailure::EdgeUseNotOnFace
                ))
            ),
            "{e:?}"
        );
    }

    #[test]
    fn reversed_trace_rejects_a_rail_edge_without_a_curve() {
        let mut f = Fixture::new();
        f.st.trace.reverse_tracing = true;
        f.fb.brep_mut().edge_mut(f.rails[1]).unwrap().curve = None;
        let e = f.run().unwrap_err();
        assert_eq!(e, rail_without_curve());
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn split_flag_with_one_geometry_reaches_topology_split() {
        let mut f = Fixture::new();
        f.st.split_original_fillet = true;
        // TopologySplit (blend.fillet_geom_p3) needs the geometry's solver, which the
        // fixture's geometry does not name (a caller's set-up): SM_ERR_NULL_POINTER
        let e = f.run().unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::FilletGeomWithoutSolver { fillet_geom: f.g })
        );
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER), "{e:?}");
    }

    /// A trace can succeed without a flush, so geometry 0's rails reach the split as the
    /// caller built them: a rail without a curve, or a mate without a uv trim curve, is
    /// the caller's set-up (`InvalidInput`), status `SM_ERR_NULL_POINTER`.
    #[test]
    fn split_rail_rejects_a_callers_rail_without_curve_or_uv_curve() {
        let mut f = Fixture::new();
        f.fb.brep_mut().edge_mut(f.rails[1]).unwrap().curve = None;
        let mut cx = Cx {
            k: &f.k,
            target: &mut f.target,
            fillets: &mut f.fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let e = c5_split_rail(&mut cx, &f.st, f.g, 1, 0.0).unwrap_err();
        assert_eq!(e, rail_without_curve());
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));

        let mut f = Fixture::new();
        f.fb.brep_mut()
            .edgeuse_mut(f.mates[0])
            .unwrap()
            .uv_trim_curve = None;
        let mut cx = Cx {
            k: &f.k,
            target: &mut f.target,
            fillets: &mut f.fb,
            solvers: GeometrySolvers::Indexed(&[]),
            error_info: None,
        };
        let e = c5_split_rail(&mut cx, &f.st, f.g, 0, 0.0).unwrap_err();
        assert_eq!(
            e,
            fail(SolverFailure::RailMateWithoutUvCurve {
                fillet_geom: f.g,
                side: 0,
            })
        );
        assert!(!e.is_defect(), "{e:?}");
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
    }

    #[test]
    fn split_flag_with_two_geometries_is_skipped() {
        let mut f = Fixture::new();
        f.st.split_original_fillet = true;
        f.add_geom(FilletGeomType::Default);
        f.run().unwrap();
    }

    #[test]
    fn self_intersection_patches_cross_sections_then_blends() {
        // default geometries without cross-section edges: nothing to do
        let mut f = Fixture::new();
        f.add_geom(FilletGeomType::Default);
        f.run().unwrap();

        // a blends geometry: CalcBlendingGeom (the fixture's geometry has no
        // GetFilletSolver(): NER). The geometry is in the caller's fillet B-rep, so the
        // missing solver link is the caller's set-up (#19811): InvalidInput, not a
        // defect, status kept
        let mut f = Fixture::new();
        f.add_geom(FilletGeomType::Blends);
        let e = f.run().unwrap_err();
        assert_eq!(
            (
                e.operation(),
                e.kind() == crate::error::ErrorKind::InvalidInput && !e.is_defect(),
                e.upstream_status()
            ),
            (
                "blend::fillet_geom::p4::FilletBrep::calc_blending_geom",
                true,
                Some(SM_ERR_NULL_POINTER)
            )
        );

        // a cross-section edge of a default geometry comes first: CalcCrossSection
        let mut f = Fixture::new();
        f.add_geom(FilletGeomType::Blends);
        let rail = f.rails[0];
        f.fb.fillet_edge_mut(rail)
            .unwrap()
            .set_fillet_edge_type(FilletEdgeType::CrossSection);
        f.fb.geom_mut(f.g).unwrap().edges.push(rail);
        // CalcCrossSection (blend.fillet_geom_p5) runs: the edge has no original face,
        // a defect with its reason (#15034) that keeps SM_ERR_NULL_POINTER (#13790)
        let e = f.run().unwrap_err();
        assert_eq!(
            (e.operation(), e.blend_failure()),
            (
                "blend::fillet_geom::p5::FilletBrep::calc_cross_section",
                Some(&BlendFailure::Defect {
                    why: crate::blend::fillet_geom::p5::FE_NO_ORIGINAL_FACE
                })
            )
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));

        // a cross-section edge of a blends geometry is not calculated
        let mut f = Fixture::new();
        let g2 = f.add_geom(FilletGeomType::CliffRollover);
        let rail = f.rails[0];
        f.fb.fillet_edge_mut(rail)
            .unwrap()
            .set_fillet_edge_type(FilletEdgeType::CrossSection);
        f.fb.geom_mut(g2).unwrap().edges.push(rail);
        f.run().unwrap();
    }

    #[test]
    fn drop_ladder_returns_the_rail_parameter() {
        let k = Kernel::default();
        let rail = line(Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 0.0, 0.0));
        let ivl = rail.natural_interval();
        let t =
            c5_drop_split_param(&k, &rail, &ivl, Point3::new(1.0, 0.5, 0.0), 1.0e-5, 0.0).unwrap();
        assert!((t - 0.25).abs() < 1.0e-12, "{t}");
    }

    #[test]
    fn bspline_surface_cast_keeps_bspline_kinds() {
        assert!(c5_bspline_surface_cast(strip()).is_some());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
