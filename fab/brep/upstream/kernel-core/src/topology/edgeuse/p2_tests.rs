
    use super::*;
    use crate::topology::{Edge, EdgeId, Edgeuse, EdgeuseOwner, Vertex};

    /// A B-rep with one edge holding a single loop-less edge use.
    fn lone_edgeuse() -> (Brep, EdgeuseId) {
        let mut b = Brep::new();
        let v = b
            .add_vertex_record(Vertex {
                point: Point3::new(0.0, 0.0, 0.0),
                tolerance: 0.0,
                ..Vertex::default()
            })
            .unwrap();
        let eu = EdgeuseId::from_index(0);
        let e = b
            .add_edge_record(Edge {
                vertices: [v, v],
                edgeuses: vec![eu],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: None,
            })
            .unwrap();
        let id = b
            .add_edgeuse_record(Edgeuse {
                edge: Some(e),
                owner: EdgeuseOwner::Unknown,
                ..Edgeuse::default()
            })
            .unwrap();
        (b, id)
    }

    // tangency-labs/smlib 666242b (SmEdgeuse::IsEdgeuseSideInSurface): a sample whose
    // point cannot be evaluated gives no evidence, `TRUE`, as for what it cannot
    // classify; upstream drops the unset point and classifies it. Coverage only: a
    // box's planes have no natural boundary, so upstream answers `TRUE` as well.
    #[test]
    fn issue_2009_side_in_surface_without_sample_points_is_true() {
        let mut k = Kernel::default();
        let b0 = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let on_k = Kernel::default();
        for eu in b0.edgeuses().ids() {
            if face(&b0, eu).unwrap().is_none() {
                continue;
            }
            let mut b = b0.clone_standing_for_self().unwrap();
            let e = edge(&b, eu).unwrap().unwrap();
            b.edge_mut(e).unwrap().curve = Some(Curve::from(
                crate::nurbs::b_spline_curve::BSplineCurve::new(3),
            ));
            let on = is_edgeuse_side_in_surface(&on_k, &b, eu, 5, None, None).unwrap();
            assert_eq!(
                on,
                EdgeuseSide {
                    in_surface: true,
                    on_natural_boundary: true
                }
            );
        }
    }

    #[test]
    fn tangent_sector_without_edge_is_false() {
        let mut b = Brep::new();
        let eu = b.add_edgeuse_record(Edgeuse::default()).unwrap();
        assert!(!is_tangent_sector(&Kernel::default(), &mut b, eu, 1.0, false, true).unwrap());
    }

    #[test]
    fn convex_with_no_samples_is_true() {
        let (mut b, eu) = lone_edgeuse();
        assert!(is_convex_radial_sector(&Kernel::default(), &mut b, eu, 0, true, 0.0).unwrap());
    }

    #[test]
    fn convex_samples_reach_evaluate_binormal() {
        // an edge use that is not in a loop has no radial partner: upstream
        // dereferences it
        let (mut b, eu) = lone_edgeuse();
        let e = is_convex_radial_sector(&Kernel::default(), &mut b, eu, 3, false, 2.0);
        assert!(!matches!(e, Err(ref x) if x.is_unported()));
    }

    #[test]
    fn step_off_needs_a_loop_edge_use() {
        // EvaluateBinormal rejects an edge use that is not in a loop (SM_ERR_INVALID_INPUT)
        let (mut b, eu) = lone_edgeuse();
        let e = evaluate_binormal_step_off(
            &Kernel::default(),
            &mut b,
            eu,
            0.5,
            0.1,
            &StepOffOptions::default(),
        )
        .unwrap_err();
        assert_eq!(e.upstream_status(), Some(1007));
    }

    #[test]
    fn rebuild_needs_a_face_use() {
        // CreateUVTrimCurve: NER(pFU)
        let (mut b, eu) = lone_edgeuse();
        let e = rebuild_uv_trim_curve(&Kernel::default(), &mut b, eu).unwrap_err();
        assert!(e.upstream_status().is_some());
    }

    #[test]
    fn notify_pre_edit_changes_nothing() {
        let (mut b, eu) = lone_edgeuse();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attrs = AttributeStore::default();
        let this = ObjectRef {
            type_code: super::super::p1::TYPE,
            key: crate::geom::attribute::ObjectKey(7),
        };
        notify(
            &mut b,
            eu,
            &mut records,
            &mut attrs,
            None,
            NotifyOperation::PreEdit,
            this,
            [None, None, None],
        )
        .unwrap();
        assert!(b.edgeuse(eu).unwrap().uv_trim_curve.is_none());
    }

    #[test]
    fn check_and_set_needs_a_face() {
        let (mut b, eu) = lone_edgeuse();
        let c = Curve::from(crate::nurbs::b_spline_curve::BSplineCurve::new(2));
        let e = check_and_set_uv_trim_curve(&Kernel::default(), &mut b, eu, c, false, None)
            .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }));
    }

    /// A `1 x 2 x 3` box and one of its edges `(brep, edge_id, convex_eu, concave_eu)`,
    /// where `convex_eu` lies in the solid shell (`IsConvexRadialSector == true`) and
    /// `concave_eu` (`mate` of `convex_eu`) lies in the infinite void shell
    /// (`IsConvexRadialSector == false`), with UV trim curves populated on the valid box.
    fn box_convex_and_concave_edgeuses() -> (Brep, EdgeId, EdgeuseId, EdgeuseId) {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0)
            .unwrap();
        let e = b.edges().ids().next().unwrap();
        let first = *b.edge(e).unwrap().edgeuses.first().unwrap();
        let other = mate(&b, first).unwrap().unwrap();
        let first_convex = is_convex_radial_sector(&k, &mut b, first, 3, false, 0.0).unwrap();
        let other_convex = is_convex_radial_sector(&k, &mut b, other, 3, false, 0.0).unwrap();
        assert_ne!(first_convex, other_convex);
        let (convex_eu, concave_eu) = if first_convex {
            (first, other)
        } else {
            (other, first)
        };
        (b, e, convex_eu, concave_eu)
    }

    /// A wire: one line edge from the origin to (1, 0, 0) in a wire shell, its two edge
    /// uses owned by the shell (no loop, no face).
    fn wire_edgeuse() -> (Brep, EdgeuseId) {
        use crate::curve::line::{BoundedLineOptions, Line};
        use crate::topology::shell::{ShellMembers, ShellType};
        use crate::topology::{Region, Shell, Vertexuse, VertexuseOwner};
        let mut b = Brep::new();
        let r = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::new()
            })
            .unwrap();
        let s = b
            .add_shell_record(Shell {
                faces: Vec::new(),
                region: Some(r),
                shell_type: ShellType::Wire,
                members: ShellMembers::Edgeuse(EdgeuseId::from_index(0)),
            })
            .unwrap();
        b.region_mut(r).unwrap().shells.push(s);
        let (p0, p1) = (Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0));
        let v0 = b
            .add_vertex_record(Vertex {
                point: p0,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        let v1 = b
            .add_vertex_record(Vertex {
                point: p1,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        let (eu0, eu1) = (EdgeuseId::from_index(0), EdgeuseId::from_index(1));
        let line = Line::bounded(
            p0,
            p1 - p0,
            &Extent1d::from_min_max(0.0, 1.0),
            &BoundedLineOptions::default(),
        );
        let e = b
            .add_edge_record(Edge {
                vertices: [v0, v1],
                edgeuses: vec![eu0, eu1],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(Curve::from(line)),
            })
            .unwrap();
        for (i, v) in [v0, v1].into_iter().enumerate() {
            let eu = EdgeuseId::from_index(i as u32);
            let vu = b
                .add_vertexuse_record(Vertexuse {
                    vertex: Some(v),
                    owner: VertexuseOwner::Edgeuse(Some(eu)),
                    ..Vertexuse::default()
                })
                .unwrap();
            b.vertex_mut(v).unwrap().vertexuses.push(vu);
            b.add_edgeuse_record(Edgeuse {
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
        (b, eu0)
    }

    #[test]
    fn wr84_valid_convex_and_concave_sectors_keep_their_answer() {
        let (b0, _, convex_eu, concave_eu) = box_convex_and_concave_edgeuses();
        let k = Kernel::default();
        for step_off in [false, true] {
            for tol_deg in [0.0, 2.0] {
                let mut b = b0.clone_standing_for_self().unwrap();
                assert!(
                    is_convex_radial_sector(&k, &mut b, convex_eu, 3, step_off, tol_deg).unwrap()
                );
                assert!(
                    !is_convex_radial_sector(&k, &mut b, concave_eu, 3, step_off, tol_deg).unwrap()
                );
            }
        }
    }

    #[test]
    fn wr84_step_off_leaving_face_domain_propagates() {
        let (mut b0, e, _, concave_eu) = box_convex_and_concave_edgeuses();
        let k = Kernel::default();

        // Inflate the edge tolerance so `20 * tolerance = 20.0` steps well outside the
        // `1 x 2 x 3` box face's UV domain (`EvaluateBinormalStepOff` -> `SM_ERR` 1001).
        b0.edge_mut(e).unwrap().tolerance = 1.0;
        let mid_t = b0.edge(e).unwrap().interval.evaluate(0.5);
        let step_err = evaluate_binormal_step_off(
            &k,
            &mut b0.clone_standing_for_self().unwrap(),
            concave_eu,
            mid_t,
            20.0,
            &StepOffOptions::default(),
        )
        .unwrap_err();
        assert_eq!(step_err.upstream_status(), Some(1001));
        assert_eq!(
            step_err.topology_failure(),
            Some(&TopologyFailure::SteppedOffFace)
        );

        // Upstream's `SER` inside `SmBoolean` would call the concave sector convex; the
        // port propagates the step-off error.
        let mut b = b0;
        let err = is_convex_radial_sector(&k, &mut b, concave_eu, 3, true, 0.0).unwrap_err();
        assert_eq!(err.upstream_status(), Some(1001));
        assert_eq!(
            err.topology_failure(),
            Some(&TopologyFailure::SteppedOffFace)
        );

        // Without step-off (`step_off_dist == 0.0`) the concave sector still evaluates
        // as `false`, and `num_samples == 0` stays `true`.
        assert!(!is_convex_radial_sector(&k, &mut b, concave_eu, 3, false, 0.0).unwrap());
        assert!(is_convex_radial_sector(&k, &mut b, concave_eu, 0, true, 0.0).unwrap());
    }

    #[test]
    fn wr84_radial_partner_step_off_failure_propagates() {
        let (mut b0, e, _, concave_eu) = box_convex_and_concave_edgeuses();
        let k = Kernel::default();

        let radial_eu = radial(&b0, concave_eu).unwrap().unwrap();
        let f_self = face(&b0, concave_eu).unwrap().unwrap();
        let f_radial = face(&b0, radial_eu).unwrap().unwrap();
        assert_ne!(f_self, f_radial);

        let mid_t = b0.edge(e).unwrap().interval.evaluate(0.5);
        let radial_at_edge = evaluate_binormal(
            &k,
            &mut b0,
            radial_eu,
            mid_t,
            false,
            &BinormalOptions::default(),
        )
        .unwrap();

        // Shrink only the radial partner's face UV domain around its midpoint UV so a
        // `0.2` step (`20 * 0.01`) succeeds on `concave_eu` (`1 x 2 x 3` face) and fails
        // on `radial_eu` (`2e-4 x 2e-4` sliver domain), exercising the second call.
        b0.face_mut(f_radial).unwrap().uv_domain = crate::geom::extent2d::Extent2d::from_bounds(
            radial_at_edge.uv.x - 1e-4,
            radial_at_edge.uv.y - 1e-4,
            radial_at_edge.uv.x + 1e-4,
            radial_at_edge.uv.y + 1e-4,
        );
        b0.edge_mut(e).unwrap().tolerance = 0.01;

        assert!(evaluate_binormal_step_off(
            &k,
            &mut b0.clone_standing_for_self().unwrap(),
            concave_eu,
            mid_t,
            0.2,
            &StepOffOptions::default(),
        )
        .is_ok());
        let radial_err = evaluate_binormal_step_off(
            &k,
            &mut b0.clone_standing_for_self().unwrap(),
            radial_eu,
            mid_t,
            0.2,
            &StepOffOptions::default(),
        )
        .unwrap_err();
        assert_eq!(radial_err.upstream_status(), Some(1001));
        assert_eq!(
            radial_err.topology_failure(),
            Some(&TopologyFailure::SteppedOffFace)
        );

        let err = is_convex_radial_sector(&k, &mut b0, concave_eu, 1, true, 2.0).unwrap_err();
        assert_eq!(err.upstream_status(), Some(1001));
        assert_eq!(
            err.topology_failure(),
            Some(&TopologyFailure::SteppedOffFace)
        );
    }

    #[test]
    fn wr84_degenerate_binormal_without_step_off_propagates() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let (b0, e, _, concave_eu) = box_convex_and_concave_edgeuses();
        let k = Kernel::default();

        let ivl = b0.edge(e).unwrap().interval;
        let mid_t = ivl.evaluate(0.5);
        let mid_pt = b0
            .edge(e)
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .evaluate_point(&k, mid_t)
            .unwrap();

        // Replace the edge's 3D curve with a constant B-spline at `mid_pt` whose tangent
        // vanishes everywhere (`EvaluateBinormal` fails with `SM_ERR` 1001 even when
        // `opt_step_off == false`).
        let pw = vec![
            CPoint::new(mid_pt.x, mid_pt.y, mid_pt.z, NOW),
            CPoint::new(mid_pt.x, mid_pt.y, mid_pt.z, NOW),
        ];
        let nl = NlCurve::new(pw, 1, vec![ivl.min(), ivl.min(), ivl.max(), ivl.max()]).unwrap();
        let mut b_const = b0.clone_standing_for_self().unwrap();
        b_const.edge_mut(e).unwrap().curve = Some(Curve::from(
            crate::nurbs::b_spline_curve::BSplineCurve::from_nurb(nl, 3, false),
        ));
        let err = is_convex_radial_sector(&k, &mut b_const, concave_eu, 1, false, 0.0).unwrap_err();
        assert_eq!(err.upstream_status(), Some(1001));

        // Uninitialised 3D B-spline curve (`nurb == None` -> `SM_ERR` 1001).
        let mut b_uninit = b0;
        b_uninit.edge_mut(e).unwrap().curve = Some(Curve::from(
            crate::nurbs::b_spline_curve::BSplineCurve::new(3),
        ));
        let uninit_err =
            is_convex_radial_sector(&k, &mut b_uninit, concave_eu, 1, false, 0.0).unwrap_err();
        // the B-spline curve without its NURB, status 1001 kept
        assert!(
            uninit_err.upstream_status() == Some(1001)
                && uninit_err.nurbs_failure()
                    == Some(&crate::error::nurbs::NurbsFailure::BSpline(
                        crate::error::nurbs::BSplineFailure::NoNurbsForm
                    )),
            "{uninit_err:?}"
        );

        // Null-dereference (`edge: None`) and dangling-id errors propagate.
        let (mut lone_b, _) = lone_edgeuse();
        let edgeless = lone_b.add_edgeuse_record(Edgeuse::default()).unwrap();
        assert!(matches!(
            is_convex_radial_sector(&k, &mut lone_b, edgeless, 1, false, 0.0),
            Err(SolidError::InvalidInput { .. })
        ));
        let dangling = EdgeuseId::from_index(999);
        assert!(matches!(
            is_convex_radial_sector(&k, &mut lone_b, dangling, 1, false, 0.0),
            Err(SolidError::NotFound { .. })
        ));
    }

    /// An edge use outside a loop bounds no face, so it has no radial sector: a wire's
    /// (owned by its shell) and one with no owner are refused with `EvaluateBinormal`'s
    /// status 1007, where upstream's `SER` reads that status as `TRUE` (#18928).
    #[test]
    fn wr84_an_edge_use_outside_a_loop_has_no_sector() {
        let k = Kernel::default();
        let (mut wire_b, wire_eu) = wire_edgeuse();
        assert!(crate::topology::edgeuse::p1::is_shell_edgeuse(&wire_b, wire_eu).unwrap());
        let (mut lone_b, lone_eu) = lone_edgeuse();
        let outside = TopologyFailure::EdgeUseNotInLoop;
        for (b, eu, step_offs) in [
            (&mut wire_b, wire_eu, &[false, true][..]),
            (&mut lone_b, lone_eu, &[false][..]),
        ] {
            for &step_off in step_offs {
                for (samples, tol_deg) in [(1, 0.0), (5, 2.0), (10, 0.0)] {
                    let err =
                        is_convex_radial_sector(&k, b, eu, samples, step_off, tol_deg).unwrap_err();
                    assert_eq!(err.upstream_status(), Some(1007), "{eu:?}: {err}");
                    assert_eq!(err.topology_failure(), Some(&outside), "{eu:?}: {err}");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
