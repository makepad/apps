
    use super::*;
    use crate::math::det;
    use crate::math::{Point3, Vec3};
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;
    use crate::surface::plane::Plane;
    use crate::topology::{Faceuse, Loopuse, LoopuseStart, Vertexuse, VertexuseOwner};

    #[test]
    fn find_vertex_sector_lifts_uv_curve_on_plane_surface() {
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let face = b.add_face(shell).unwrap();
        b.face_mut(face).unwrap().surface =
            Some(Surface::from(Plane::from_normal(Point3::ZERO, Vec3::Z)));

        let faceuse = b
            .add_faceuse_record(Faceuse {
                face: Some(face),
                ..Faceuse::default()
            })
            .unwrap();
        b.face_mut(face).unwrap().faceuse = Some(faceuse);
        let loopuse = b
            .add_loopuse_record(Loopuse {
                faceuse: Some(faceuse),
                ..Loopuse::default()
            })
            .unwrap();
        b.faceuse_mut(faceuse).unwrap().loopuses.push(loopuse);
        let vertex = b.add_vertex(Point3::ZERO).unwrap();
        let vertexuse = b
            .add_vertexuse_record(Vertexuse {
                vertex: Some(vertex),
                owner: VertexuseOwner::Loopuse(Some(loopuse)),
                ..Vertexuse::default()
            })
            .unwrap();
        b.loopuse_mut(loopuse).unwrap().start = LoopuseStart::Vertexuse(Some(vertexuse));
        b.vertex_mut(vertex).unwrap().vertexuses.push(vertexuse);

        let mut uv_data = allocate_nurb_curve(2, 2, 5).unwrap();
        for (point, (u, v)) in
            uv_data
                .cpts_mut()
                .iter_mut()
                .zip([(0.1, 0.2), (0.5, 0.9), (0.9, 0.3)])
        {
            point.x = u;
            point.y = v;
            point.z = f64::MAX;
            point.w = -f64::MAX;
        }
        uv_data
            .knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        let uv_curve = Curve::from(BSplineCurve::from_nurb(uv_data, 2, false));
        let result = find_vertex_sector(
            &Kernel::default(),
            &mut b,
            face,
            FindVertexSectorArgs {
                vertex,
                curve: &uv_curve,
                uv_curve: None,
                param_at_vertex: 0.0,
                param_ivl_end: 1.0,
                orientation: OrientType::Same,
                zone_tol_3d: 0.0,
                validate_sector: false,
                uv_space_okay: true,
            },
        )
        .unwrap();

        assert_eq!(result.vertexuse, Some(vertexuse));
    }

    #[test]
    fn find_vertex_sector_handles_second_generatrix_at_cone_apex_without_uv_curve() -> Result<()> {
        let mut k = Kernel::default();
        let mut cone =
            crate::primitive::api_primitives::create_cone(&mut k, Point3::ZERO, 5.0, 0.0, 25.0)?;
        cone.set_editing_enabled(true);
        let cone_face = cone
            .faces()
            .ids()
            .find(|&f| {
                cone.face(f)
                    .ok()
                    .and_then(|fc| fc.surface.as_ref())
                    .is_some_and(|s| {
                        matches!(s.kind(), crate::surface::surface::SurfaceKind::Cone(_))
                    })
            })
            .expect("conical face");
        let apex = cone
            .vertices()
            .ids()
            .find(|&v| {
                cone.vertex(v)
                    .is_ok_and(|vt| (vt.point.z - 25.0).abs() < 1e-6)
            })
            .expect("cone apex vertex");
        let p_apex = cone.vertex(apex)?.point;
        let p_neg = Point3::new(0.0, -3.0, 10.0);
        let p_pos = Point3::new(0.0, 3.0, 10.0);

        let mut state = crate::topology::brep::p2::ArenaNotifyState::new(&cone);
        let v_neg = {
            let mut env = state.env(None);
            crate::topology::brep::p9::make_vertex_loop(
                &mut cone,
                cone_face,
                p_neg,
                OrientType::Same,
                &mut env,
            )?
            .1
        };
        let v_pos = {
            let mut env = state.env(None);
            crate::topology::brep::p9::make_vertex_loop(
                &mut cone,
                cone_face,
                p_pos,
                OrientType::Same,
                &mut env,
            )?
            .1
        };

        let l1 = Curve::from(crate::curve::line::Line::create_line_segment(
            3, p_apex, p_neg, None,
        )?);
        let l2 = Curve::from(crate::curve::line::Line::create_line_segment(
            3, p_apex, p_pos, None,
        )?);
        let mut eo1 = crate::topology::brep::p5::EdgeInFace::default();
        crate::topology::brep::p5::make_edge_in_face(
            &mut k,
            &mut cone,
            true,
            Some(cone_face),
            Some(apex),
            Some(v_neg),
            l1.clone(),
            None,
            l1.natural_interval(),
            OrientType::Same,
            1e-5,
            &mut eo1,
            None,
        )?;
        assert!(eo1.edge.is_some(), "first slit from cone apex must imprint");

        let sector = find_vertex_sector(
            &k,
            &mut cone,
            cone_face,
            FindVertexSectorArgs {
                vertex: apex,
                curve: &l2,
                uv_curve: None,
                param_at_vertex: l2.natural_interval().min(),
                param_ivl_end: l2.natural_interval().max(),
                orientation: OrientType::Same,
                zone_tol_3d: 1e-5,
                validate_sector: false,
                uv_space_okay: true,
            },
        )?;
        assert!(
            sector.vertexuse.is_some(),
            "second generatrix leaving cone apex must find its vertex sector without a UV curve"
        );

        let mut eo2 = crate::topology::brep::p5::EdgeInFace::default();
        crate::topology::brep::p5::make_edge_in_face(
            &mut k,
            &mut cone,
            true,
            Some(cone_face),
            Some(apex),
            Some(v_pos),
            l2.clone(),
            None,
            l2.natural_interval(),
            OrientType::Same,
            1e-5,
            &mut eo2,
            None,
        )?;
        assert!(
            eo2.edge.is_some(),
            "second slit from cone apex must imprint"
        );
        Ok(())
    }

    /// A stored edge may miss the 3D meridian while its boundary on the
    /// cylinder crosses the periodic seam. The normal gap is representation
    /// error, not evidence that the face's boundary stays on one side.
    #[test]
    fn an_offset_boundary_still_crosses_its_cylinders_seam() {
        use crate::curve::line::Line;
        use crate::heal::face_props::HealerOpType;
        use crate::kernel::UpstreamFixes;
        use crate::primitive::api_primitives::create_cylinder_surface;
        use crate::topology::brep::p1::HealLoopHandle;
        use crate::topology::{
            Edge, Edgeuse, EdgeuseId, EdgeuseOwner, FaceuseId, Loop, LoopId, LoopuseId, Region,
            Shell, VertexuseId,
        };

        let k = Kernel {
            fixes: UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut b = Brep::new();
        let region = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let shell = b
            .add_shell_record(Shell {
                region: Some(region),
                ..Shell::default()
            })
            .unwrap();
        let face = b.add_face(shell).unwrap();
        let mut surface = Surface::from(
            create_cylinder_surface(&k, Point3::new(0.0, 0.0, -1.0), 1.0, 3.0).unwrap(),
        );
        surface.set_owner(Some(ObjectRef {
            type_code: crate::topology::face::p2::TYPE,
            key: ObjectKey(1),
        }));
        let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let tolerance = b.tolerance();
        {
            let f = b.face_mut(face).unwrap();
            f.surface = Some(surface);
            f.uv_domain = domain;
            f.tolerance = tolerance;
            f.faceuse = Some(FaceuseId::from_index(0));
            f.loops.push(LoopId::from_index(0));
        }
        for (i, orientation) in [OrientType::Same, OrientType::Opposite]
            .into_iter()
            .enumerate()
        {
            b.add_faceuse_record(Faceuse {
                shell: Some(shell),
                face: Some(face),
                mate: Some(FaceuseId::from_index((1 - i) as u32)),
                orientation,
                loopuses: vec![LoopuseId::from_index(i as u32)],
                ..Faceuse::default()
            })
            .unwrap();
            b.add_loopuse_record(Loopuse {
                faceuse: Some(FaceuseId::from_index(i as u32)),
                loop_: Some(LoopId::from_index(0)),
                mate: Some(LoopuseId::from_index((1 - i) as u32)),
                start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index((4 * i) as u32))),
                orientation: OrientType::Same,
            })
            .unwrap();
        }
        b.add_loop_record(Loop {
            face,
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(0)),
        })
        .unwrap();

        let x = 1.0 + 1.0 / 1_048_576.0;
        let half_width = 1.0 / 512.0;
        let points = [
            Point3::new(x, -half_width, 0.0),
            Point3::new(x, half_width, 0.0),
            Point3::new(x, half_width, 1.0),
            Point3::new(x, -half_width, 1.0),
        ];
        let vertices = points.map(|p| b.add_vertex(p).unwrap());
        let seam = Curve::from(Line::from_points(
            Point3::new(1.0, 0.0, -1.0),
            Point3::new(1.0, 0.0, 2.0),
            3,
        ));
        for i in 0..4 {
            let curve = Curve::from(Line::from_points(points[i], points[(i + 1) % 4], 3));
            let interval = curve.natural_interval();
            assert!(seam
                .proved_disjoint(&k, seam.natural_interval(), &curve, interval)
                .unwrap());
            b.add_edge_record(Edge {
                vertices: [vertices[i], vertices[(i + 1) % 4]],
                edgeuses: vec![
                    EdgeuseId::from_index(i as u32),
                    EdgeuseId::from_index((4 + i) as u32),
                ],
                interval,
                tolerance,
                curve: Some(curve),
            })
            .unwrap();
        }
        for side in 0..2 {
            for i in 0..4 {
                let at = 4 * side + i;
                let vertex = vertices[(i + side) % 4];
                let vu = b
                    .add_vertexuse_record(Vertexuse {
                        vertex: Some(vertex),
                        owner: VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(at as u32))),
                        ..Vertexuse::default()
                    })
                    .unwrap();
                assert_eq!(vu, VertexuseId::from_index(at as u32));
                b.vertex_mut(vertex).unwrap().vertexuses.push(vu);
                b.add_edgeuse_record(Edgeuse {
                    edge: Some(EdgeId::from_index(i as u32)),
                    owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(side as u32))),
                    ccw: Some(EdgeuseId::from_index(
                        (4 * side + (i + 1 + 2 * side) % 4) as u32,
                    )),
                    cw: Some(EdgeuseId::from_index(
                        (4 * side + (i + 3 - 2 * side) % 4) as u32,
                    )),
                    vertexuse: Some(vu),
                    orientation: if side == 0 {
                        OrientType::Same
                    } else {
                        OrientType::Opposite
                    },
                    ..Edgeuse::default()
                })
                .unwrap();
            }
        }
        let mut props: FaceProps<HealLoopHandle> = FaceProps::new();
        props
            .set_props_stage2_mut(&k, &mut b, face, 0, HealerOpType::All)
            .unwrap();
        let objects = BrepSeamObjects::<HealLoopHandle, _>::new(&k, &b, face).unwrap();
        assert!(props
            .crv_class_u
            .as_ref()
            .unwrap()
            .is_crossed_by_edge(&objects)
            .unwrap());
        assert!(props.bad_crossed_seam.is_true());
        assert_eq!(props.bad_crossed_seam_dir, SurfParamType::U);
    }
    #[test]
    fn seam_trim_identity_uses_the_whole_curve() {
        use crate::curve::line::Line;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let along = Curve::from(Line::from_points(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            2,
        ));
        assert!(trim_on_seam(&along, SurfParamType::U, 0.0));
        assert!(!trim_on_seam(&along, SurfParamType::V, 0.0));
        let mut invalid =
            Line::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0), 2);
        invalid.make_nurb().unwrap();
        invalid.set_analytic_domain(Extent1d::from_min_max(0.0, f64::INFINITY));
        assert!(invalid.natural_interval().max().is_finite());
        assert!(!trim_on_seam(&Curve::from(invalid), SurfParamType::U, 0.0));
        let spline = |x: [f64; 3], weights: [f64; 3]| {
            Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(
                    x.into_iter()
                        .zip(weights)
                        .enumerate()
                        .map(|(i, (x, w))| CPoint::new(x, i as f64, 0.0, w))
                        .collect(),
                    2,
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .unwrap(),
                2,
                false,
            ))
        };
        let rational = spline([0.5, 1.0, 0.5], [1.0, 2.0, 1.0]);
        assert!(trim_on_seam(&rational, SurfParamType::U, 0.5));
        // x(t)=(2t-1)^2 touches the seam only at the interior midpoint.
        let touching = spline([1.0, -1.0, 1.0], [NOW; 3]);
        assert!(!trim_on_seam(&touching, SurfParamType::U, 0.0));
        let crossing = spline([-1.0, 0.0, 1.0], [NOW; 3]);
        assert!(!trim_on_seam(&crossing, SurfParamType::U, 0.0));
        // The rounded product equals the stored coefficient, but the exact
        // product of the stored doubles does not. It cannot prove identity.
        let rounded = spline([0.1 * 0.3; 3], [0.3; 3]);
        assert!(!trim_on_seam(&rounded, SurfParamType::U, 0.1));
        let mixed = spline([0.5, 1.0, 0.5], [NOW, 2.0, NOW]);
        assert!(!trim_on_seam(&mixed, SurfParamType::U, 0.5));
    }

    #[test]
    fn seam_segments_must_cover_the_whole_trim() {
        use crate::curve::line::Line;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW, NOZ};

        let k = Kernel::default();
        let lines = [0.0, 1.0].map(|u| {
            Curve::from(Line::from_points(
                Point3::new(u, -1.0, 0.0),
                Point3::new(u, 2.0, 0.0),
                3,
            ))
        });
        let span = covered_seam_span(&lines, SurfParamType::U).unwrap();
        let boundary = SeamBoundary {
            lines,
            fixed: [0.0, 1.0],
            direction: SurfParamType::U,
            span,
        };
        let outside = Curve::from(Line::from_points(
            Point3::new(-0.5, 10.0, 0.0),
            Point3::new(0.5, 10.0, 0.0),
            3,
        ));
        // It crosses u=0 beyond the finite segment. Segment disjointness alone
        // cannot exclude a crossing of the infinite parameter-domain side.
        assert!(boundary.lines[0]
            .proved_disjoint(
                &k,
                boundary.lines[0].natural_interval(),
                &outside,
                outside.natural_interval()
            )
            .unwrap());
        assert!(!boundary
            .separates_trim(&k, &outside, outside.natural_interval())
            .unwrap());
        let clear = Curve::from(Line::from_points(
            Point3::new(0.25, 0.25, 0.0),
            Point3::new(0.75, 0.75, 0.0),
            3,
        ));
        assert!(boundary
            .separates_trim(&k, &clear, clear.natural_interval())
            .unwrap());
        let clear_2d = BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(0.25, 0.25, NOZ, NOW),
                    CPoint::new(0.75, 0.75, NOZ, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        );
        let clear_2d = Curve::from(clear_2d);
        assert!(boundary
            .separates_trim(&k, &clear_2d, clear_2d.natural_interval())
            .unwrap());
        let raised = Curve::from(Line::from_points(
            Point3::new(-0.5, 0.5, 1.0),
            Point3::new(0.5, 0.5, 1.0),
            3,
        ));
        // UV uses x,y only: separation on a stored z cannot excuse u=0.
        assert!(boundary.lines[0]
            .proved_disjoint(
                &k,
                boundary.lines[0].natural_interval(),
                &raised,
                raised.natural_interval()
            )
            .unwrap());
        assert!(!boundary
            .separates_trim(&k, &raised, raised.natural_interval())
            .unwrap());
        // The same UV definition over this edge interval has u in [1/4,1/2].
        assert!(boundary
            .separates_trim(&k, &raised, Extent1d::from_min_max(0.75, 1.0))
            .unwrap());
    }

    #[test]
    fn raw_seam_touches_use_their_original_edge_verdicts() {
        use crate::intersect::curve_class::p1::TouchData;
        use crate::topology::brep::p1::HealLoopHandle;
        use crate::topology::{Loop, LoopId, LoopuseId};

        let k = Kernel::default();
        let mut b = Brep::new();
        let shell = b.add_shell().unwrap();
        let f = b.add_face(shell).unwrap();
        let l = b
            .add_loop_record(Loop {
                face: f,
                loopuse: Some(LoopuseId::from_index(0)),
                edges: Vec::new(),
            })
            .unwrap();
        assert_eq!(l, LoopId::from_index(0));
        b.add_loopuse_record(Loopuse {
            loop_: Some(l),
            start: LoopuseStart::Edgeuse(None),
            ..Loopuse::default()
        })
        .unwrap();
        let objects = BrepSeamObjects::<HealLoopHandle, _>::new(&k, &b, f).unwrap();
        let safe = HealLoopHandle::from_topology(EntityRef::Edge(EdgeId::from_index(0))).unwrap();
        let crossing =
            HealLoopHandle::from_topology(EntityRef::Edge(EdgeId::from_index(1))).unwrap();
        let curve = HealLoopHandle::temporary(0, ClassObjectKind::Curve).unwrap();
        let mut class = CurveClassification::with_curve_interval(
            &k,
            curve,
            Extent1d::from_min_max(0.0, 1.0),
            k.tolerances.zone_tol_3d,
        );
        class
            .at_mut(0)
            .unwrap()
            .start
            .set_class_object(PointClassType::Edge, Some(safe));
        class
            .at_mut(0)
            .unwrap()
            .end
            .set_class_object(PointClassType::Edge, Some(crossing));
        let touch = |index| TouchData {
            connected_to: Some(HealLoopHandle::from_loop(l)),
            loop_dir: CrvDirOnFaceType::In,
            loop_index: 0,
            param: index as f64,
            pt_classify_index: index,
            pt_classify: None,
        };
        let mut excludes = |edge| Ok(edge == Some(safe));
        assert!(!touches_seam_boundary(&objects, &class, &[touch(0)], &mut excludes).unwrap());
        // Both touches connect to the same loop: the safe edge cannot excuse
        // the other edge, named by the first interval's end classification.
        assert!(
            touches_seam_boundary(&objects, &class, &[touch(0), touch(1)], &mut excludes).unwrap()
        );
        assert!(
            touches_seam_boundary(&objects, &class, &[touch(u64::MAX)], &mut excludes).unwrap()
        );
        let vertex =
            HealLoopHandle::from_topology(EntityRef::Vertex(VertexId::from_index(0))).unwrap();
        class
            .at_mut(0)
            .unwrap()
            .start
            .set_class_object(PointClassType::Vertex, Some(vertex));
        assert!(touches_seam_boundary(&objects, &class, &[touch(0)], &mut excludes).unwrap());
    }

    /// The face surface's handle in the line solve of
    /// [`a_line_lying_on_a_cylinders_side_is_its_range_not_a_failure`]: its natural (u, v) domain.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct SideHandle(Extent2d);

    impl SolutionObject for SideHandle {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Surface
        }
        fn natural_uv_domain(&self) -> Option<Extent2d> {
            Some(self.0)
        }
    }

    /// A line lying on a face's surface (a ruling of a cylinder's side, here through (3, 4) on the
    /// radius-5 cylinder about +Z, z 0..10, and on its seam through (5, 0)) is the surface's range
    /// solution, which the face then keeps where it classifies to the face. The surface's
    /// coincidence check solves for a point on the face's own surface, whose face it reaches
    /// through the caller holding the face, as upstream's surface reaches its face: the answer is
    /// no single place (no `SingleValue`) and never a failure of the face binding.
    #[test]
    fn a_line_lying_on_a_cylinders_side_is_its_range_not_a_failure() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 5.0, 10.0)
                .unwrap();
        let side = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|f| {
                matches!(
                    crate::topology::face::surface(&b, *f)
                        .unwrap()
                        .map(Surface::kind),
                    Some(crate::surface::surface::SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let s = crate::topology::face::surface(&b, side).unwrap().unwrap();
        let handle = SideHandle(s.natural_uv_domain_with_nurb(&k).unwrap());
        let domain = crate::topology::face::uv_domain(&b, side).unwrap();
        let tol = crate::topology::face::tolerance(&b, side).unwrap();
        for through in [Point3::new(3.0, 4.0, 5.0), Point3::new(5.0, 0.0, 5.0)] {
            let solutions = global_line_intersect(
                &k,
                &mut b,
                side,
                handle,
                &domain,
                through,
                Vec3::Z,
                None,
                false,
                tol,
            );
            let solutions = match solutions {
                Ok(s) => s,
                Err(e) => panic!("through {through:?}: {e:?}"),
            };
            // a ruling on the seam is also the face's boundary edge: the face solve may leave
            // it to the edge solves, so only a ruling inside the face must be the range
            assert!(
                through.y == 0.0
                    || solutions
                        .as_slice()
                        .iter()
                        .any(|s| s.solution_type == SolutionType::RangeOfValues),
                "through {through:?}: the ruling must come back as a range: {solutions:?}"
            );
            assert!(
                solutions
                    .as_slice()
                    .iter()
                    .all(|s| s.solution_type != SolutionType::SingleValue),
                "through {through:?}: {solutions:?}"
            );
        }
    }

    /// One line of the solution types and their line parameters (`parameters[0]`).
    fn line_solutions(solutions: &[crate::geom::solution_array::Solution<SideHandle>]) -> String {
        if solutions.is_empty() {
            return "none".to_string();
        }
        solutions
            .iter()
            .map(|sol| match sol.solution_type {
                SolutionType::RangeOfValues => format!(
                    "RangeOfValues({}..{})",
                    sol.start.parameters[0], sol.end.parameters[0]
                ),
                other => format!("{other:?}({})", sol.start.parameters[0]),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// A near-axial line through a cylinder's seam is one point on the side, not a range and not
    /// nothing.
    ///
    /// Radius 20, height 40, axis +Z, base at the origin (`create_cylinder`). Closed form: on
    /// x^2 + y^2 = 400 the line (20 + t sin phi, 0, 20 + t cos phi) meets the infinite cylinder
    /// at t = 0 and at t = -40/sin phi. t = 0 is on the side (z = 20). The other root has
    /// |t| = 40/|sin phi|, which for phi <= 1e-3 is at least about 40000, so z is far outside
    /// [0, 40]. The finite side therefore meets the line once, at t = 0: a
    /// `SolutionType::SingleValue` whose line parameter is that t. A `RangeOfValues` alone is
    /// the line lying on the face, which is not a meeting. The same line rotated 33 degrees off
    /// the seam, through (20 cos 33 degrees, 20 sin 33 degrees, 20) in direction
    /// (sin phi cos 33 degrees, sin phi sin 33 degrees, cos phi), is that same single meeting.
    #[test]
    fn a_near_axial_line_through_a_cylinders_seam_is_a_point() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_cylinder(&mut k, Point3::ZERO, 20.0, 40.0)
                .unwrap();
        let sides: Vec<_> = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|f| {
                matches!(
                    crate::topology::face::surface(&b, *f)
                        .unwrap()
                        .map(Surface::kind),
                    Some(crate::surface::surface::SurfaceKind::Cone(c)) if c.is_cylinder()
                )
            })
            .collect();
        assert_eq!(sides.len(), 1, "one cylindrical side: {sides:?}");
        let side = sides[0];
        let s = crate::topology::face::surface(&b, side).unwrap().unwrap();
        let handle = SideHandle(s.natural_uv_domain_with_nurb(&k).unwrap());
        let domain = crate::topology::face::uv_domain(&b, side).unwrap();
        let tol = crate::topology::face::tolerance(&b, side).unwrap();
        // (place, azimuth off the +X seam in degrees, tilt phi off +Z in radians).
        let cases: [(&str, f64, f64); 9] = [
            ("seam", 0.0, 1e-6),
            ("seam", 0.0, 5e-6),
            ("seam", 0.0, 1e-4),
            ("seam", 0.0, 1e-3),
            ("off seam", 33.0, 1e-7),
            ("off seam", 33.0, 1e-6),
            ("off seam", 33.0, 5e-6),
            ("off seam", 33.0, 1e-4),
            ("off seam", 33.0, 1e-3),
        ];
        let mut report = Vec::new();
        let mut failed = false;
        for (place, azimuth_deg, phi) in cases {
            let azimuth = azimuth_deg.to_radians();
            let (sin_a, cos_a) = det::sin_cos(azimuth);
            let (sin_p, cos_p) = det::sin_cos(phi);
            let through = Point3::new(20.0 * cos_a, 20.0 * sin_a, 20.0);
            let direction = Vec3::new(sin_p * cos_a, sin_p * sin_a, cos_p);
            let line = match global_line_intersect(
                &k, &mut b, side, handle, &domain, through, direction, None, false, tol,
            ) {
                Err(error) => {
                    failed = true;
                    format!("FAIL {place} phi={phi:.1e}: error {error:?}")
                }
                Ok(solutions) => {
                    let described = line_solutions(solutions.as_slice());
                    let kept = solutions.as_slice().iter().any(|sol| {
                        sol.solution_type == SolutionType::SingleValue
                            && sol.start.parameters[0].abs() <= 1e-6
                    });
                    if !kept {
                        failed = true;
                    }
                    format!(
                        "{} {place} phi={phi:.1e}: {described}",
                        if kept { "PASS" } else { "FAIL" }
                    )
                }
            };
            report.push(line);
        }
        assert!(
            !failed,
            "a near-axial line through a cylinder seam is a point:\n{}",
            report.join("\n")
        );
    }

    #[test]
    fn zero_alloc_getters_match_loopuse_walks_for_large_and_multi_loop_faces() {
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;

        let mut k = Kernel::default();
        // 24-gon outer loop (>16 edges -> exercises BTreeSet dedup switch) plus 2 square holes.
        let mut curves = Vec::new();
        let n = 24usize;
        for i in 0..n {
            let a0 = 2.0 * core::f64::consts::PI * (i as f64) / (n as f64);
            let a1 = 2.0 * core::f64::consts::PI * (((i + 1) % n) as f64) / (n as f64);
            let (s0, c0) = det::sin_cos(a0);
            let (s1, c1) = det::sin_cos(a1);
            curves.push(Curve::from(
                create_line_segment(
                    Point3::new(50.0 * c0, 50.0 * s0, 0.0),
                    Point3::new(50.0 * c1, 50.0 * s1, 0.0),
                )
                .unwrap(),
            ));
        }
        for (cx, cy) in [(-15.0, 0.0), (15.0, 0.0)] {
            let pts = [
                Point3::new(cx - 3.0, cy - 3.0, 0.0),
                Point3::new(cx + 3.0, cy - 3.0, 0.0),
                Point3::new(cx + 3.0, cy + 3.0, 0.0),
                Point3::new(cx - 3.0, cy + 3.0, 0.0),
                Point3::new(cx - 3.0, cy - 3.0, 0.0),
            ];
            for w in pts.windows(2) {
                curves.push(Curve::from(create_line_segment(w[0], w[1]).unwrap()));
            }
        }
        let b = create_planar_faces(&mut k, &curves).unwrap();
        let f = b.face_list()[0];
        let lus = upward_loopuses(&b, f, false, None).unwrap();
        assert_eq!(lus.len(), 3);

        let expected_edges: Vec<EdgeId> = lus
            .iter()
            .flat_map(|&lu| loopuse::edges(&b, lu, None).unwrap())
            .map(Option::unwrap)
            .collect();
        let expected_verts: Vec<VertexId> = lus
            .iter()
            .flat_map(|&lu| loopuse::vertices(&b, lu, None).unwrap())
            .map(Option::unwrap)
            .collect();
        let expected_eus: Vec<EdgeuseId> = lus
            .iter()
            .flat_map(|&lu| loopuse::edgeuses(&b, lu, None, None).unwrap())
            .collect();
        let expected_vus: Vec<VertexuseId> = lus
            .iter()
            .flat_map(|&lu| loopuse::vertexuses(&b, lu, None).unwrap())
            .map(Option::unwrap)
            .collect();

        assert_eq!(edges(&b, f, None, false, None).unwrap(), expected_edges);
        assert_eq!(vertices(&b, f, None, false, None).unwrap(), expected_verts);
        assert_eq!(upward_edgeuses(&b, f, false, None).unwrap(), expected_eus);
        assert_eq!(upward_vertexuses(&b, f, false, None).unwrap(), expected_vus);
    }

    #[test]
    fn filtered_getters_match_loopuse_filter_calls_on_corrupt_loops() {
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;
        use core::cell::Cell;

        let mut k = Kernel::default();
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
        ];
        let curves: Vec<Curve> = pts
            .windows(2)
            .map(|w| Curve::from(create_line_segment(w[0], w[1]).unwrap()))
            .collect();
        let b = create_planar_faces(&mut k, &curves).unwrap();
        let f = b.face_list()[0];
        let lu = upward_loopuses(&b, f, false, None).unwrap()[0];
        let eus = loopuse::edgeuses(&b, lu, None, None).unwrap();

        // Missing edge on the 2nd edgeuse: filter must only run once per valid edge, never
        // twice via a fallback restart.
        let mut b_missing_edge = b.clone_standing_for_self().unwrap();
        b_missing_edge.edgeuse_mut(eus[1]).unwrap().edge = None;
        let face_calls = Cell::new(0usize);
        let lu_calls = Cell::new(0usize);
        let _ = edges(
            &b_missing_edge,
            f,
            Some(&|_| {
                face_calls.set(face_calls.get() + 1);
                true
            }),
            false,
            None,
        );
        let _ = loopuse::edges(
            &b_missing_edge,
            lu,
            Some(&|_| {
                lu_calls.set(lu_calls.get() + 1);
                true
            }),
        );
        assert_eq!(face_calls.get(), lu_calls.get());

        // Broken CCW chain: filter must never be invoked before chain validation fails.
        let mut b_open = b.clone_standing_for_self().unwrap();
        b_open.edgeuse_mut(eus[1]).unwrap().ccw = Some(eus[1]);
        let face_v_calls = Cell::new(0usize);
        let lu_v_calls = Cell::new(0usize);
        assert!(vertices(
            &b_open,
            f,
            Some(&|_| {
                face_v_calls.set(face_v_calls.get() + 1);
                true
            }),
            false,
            None,
        )
        .is_err());
        assert!(loopuse::vertices(
            &b_open,
            lu,
            Some(&|_| {
                lu_v_calls.set(lu_v_calls.get() + 1);
                true
            }),
        )
        .is_err());
        assert_eq!(face_v_calls.get(), 0);
        assert_eq!(face_v_calls.get(), lu_v_calls.get());
    }

    #[test]
    fn can_defer_missing_seam_rejects_missing_nurb_bspline_and_struts() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;

        let mut k = Kernel::default();
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(10.0, 10.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
        ];
        let curves: Vec<Curve> = pts
            .windows(2)
            .map(|w| Curve::from(create_line_segment(w[0], w[1]).unwrap()))
            .collect();
        let mut b = create_planar_faces(&mut k, &curves).unwrap();
        let f = b.face_list()[0];
        crate::topology::face::p3::create_uv_trim_curves(&k, &mut b, f, false, None).unwrap();
        let lu = upward_loopuses(&b, f, false, None).unwrap()[0];
        let eus = loopuse::edgeuses(&b, lu, None, None).unwrap();
        let eu1 = eus[0];
        let e1 = b.edgeuse(eu1).unwrap().edge.unwrap();
        let vu = b.edgeuse(eu1).unwrap().vertexuse.unwrap();
        let v = b.vertexuse(vu).unwrap().vertex.unwrap();
        let eu1_param = b.edge(e1).unwrap().interval.min();

        // Clean planar corner with linear edges and cached trims can defer.
        assert!(can_defer_missing_seam(
            &k, &b, f, v, eu1, e1, eu1_param, true
        ));

        // Replacing edge 1's 3D curve with a NURB-less B-spline must disable deferral so the
        // eager seam check propagates the missing-NURB tangent evaluation error.
        let mut b_no_nurb = b.clone_standing_for_self().unwrap();
        b_no_nurb.edge_mut(e1).unwrap().curve = Some(Curve::from(BSplineCurve::new(3)));
        assert!(!can_defer_missing_seam(
            &k, &b_no_nurb, f, v, eu1, e1, eu1_param, true
        ));

        // Strut corner (`radial(eu1) == Some(eu_cw)`) must also disable deferral.
        let mut b_strut = b.clone_standing_for_self().unwrap();
        let eu_cw = b_strut.edgeuse(eu1).unwrap().cw.unwrap();
        b_strut.edgeuse_mut(eu_cw).unwrap().edge = Some(e1);
        b_strut.edge_mut(e1).unwrap().edgeuses = vec![eu1, eu_cw];
        assert_eq!(eu1::radial(&b_strut, eu1).unwrap(), Some(eu_cw));
        assert!(!can_defer_missing_seam(
            &k, &b_strut, f, v, eu1, e1, eu1_param, true
        ));
    }

    #[test]
    fn assert_test_face37_indexed_matches_unindexed_multi_hole_valid_nested_and_unbounded() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;
        use std::collections::BTreeSet;

        let mut k = Kernel::default();
        // Outer square [0, 100]^2 + 4x4 = 16 disjoint inner holes (> threshold 8).
        let mut curves = Vec::new();
        let add_rect = |curves: &mut Vec<Curve>, x0: f64, y0: f64, x1: f64, y1: f64| {
            let pts = [
                Point3::new(x0, y0, 0.0),
                Point3::new(x1, y0, 0.0),
                Point3::new(x1, y1, 0.0),
                Point3::new(x0, y1, 0.0),
                Point3::new(x0, y0, 0.0),
            ];
            for w in pts.windows(2) {
                curves.push(Curve::from(create_line_segment(w[0], w[1]).unwrap()));
            }
        };
        add_rect(&mut curves, 0.0, 0.0, 100.0, 100.0);
        for ix in 0..4 {
            for iy in 0..4 {
                let cx = 12.5 + 25.0 * f64::from(ix);
                let cy = 12.5 + 25.0 * f64::from(iy);
                add_rect(&mut curves, cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0);
            }
        }
        let mut base = create_planar_faces(&mut k, &curves).unwrap();
        let f = base.face_list()[0];
        crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut base).unwrap();
        let loops = super::super::p2::loops(&base, f, false, None).unwrap();
        assert_eq!(loops.len(), 17);

        let check_both = |b: &Brep, expected: bool, label: &str| {
            let k_fast = Kernel {
                memoize_curve_caches: true,
                ..Kernel::default()
            };
            let mut b_fast = b.clone_standing_for_self().unwrap();
            let r_fast = assert_test_face37(&k_fast, &mut b_fast, f).unwrap();

            let k_full = Kernel {
                memoize_curve_caches: false,
                ..Kernel::default()
            };
            let mut b_full = b.clone_standing_for_self().unwrap();
            let r_full = assert_test_face37(&k_full, &mut b_full, f).unwrap();

            assert_eq!(r_fast, expected, "{label} (indexed)");
            assert_eq!(r_full, expected, "{label} (unindexed)");
        };

        // 1. All 16 holes disjoint -> pass.
        check_both(&base, true, "disjoint 16 holes");

        // 2. Drop UV trims on hole #12 -> exercises unbounded hull + mid-walk stale refresh.
        let mut missing_trims = base.clone_standing_for_self().unwrap();
        for eu in loopuse::loop_edgeuses(&missing_trims, loops[12]).unwrap() {
            missing_trims.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            if let Some(m) = eu1::mate(&missing_trims, eu).unwrap() {
                missing_trims.edgeuse_mut(m).unwrap().uv_trim_curve = None;
            }
        }
        check_both(&missing_trims, true, "missing trims on hole 12");

        // 3. Shrink & shift hole #15 strictly inside hole #14 -> fail identically.
        let mut nested = base.clone_standing_for_self().unwrap();
        let center_of = |b: &Brep, l: LoopId| {
            let mut sx = 0.0;
            let mut sy = 0.0;
            let mut n = 0usize;
            for v in loopuse::loop_vertices(b, l).unwrap().into_iter().flatten() {
                let p = b.vertex(v).unwrap().point;
                sx += p.x;
                sy += p.y;
                n += 1;
            }
            (sx / n as f64, sy / n as f64)
        };
        let (cx14, cy14) = center_of(&nested, loops[14]);
        let (cx15, cy15) = center_of(&nested, loops[15]);
        let scale = 0.4;
        let eus15 = loopuse::loop_edgeuses(&nested, loops[15]).unwrap();
        let mut moved_verts = BTreeSet::new();
        for &eu in &eus15 {
            let e = eu1::edge(&nested, eu).unwrap().unwrap();
            for v in nested.edge(e).unwrap().vertices {
                if moved_verts.insert(v) {
                    let p = nested.vertex(v).unwrap().point;
                    let nx = cx14 + (p.x - cx15) * scale;
                    let ny = cy14 + (p.y - cy15) * scale;
                    nested.vertex_mut(v).unwrap().point = Point3::new(nx, ny, p.z);
                }
            }
        }
        for &eu in &eus15 {
            let e = eu1::edge(&nested, eu).unwrap().unwrap();
            let [v0, v1] = nested.edge(e).unwrap().vertices;
            let p0 = nested.vertex(v0).unwrap().point;
            let p1 = nested.vertex(v1).unwrap().point;
            let seg = Curve::from(create_line_segment(p0, p1).unwrap());
            let ivl = seg.natural_interval();
            let edge_rec = nested.edge_mut(e).unwrap();
            edge_rec.curve = Some(seg);
            edge_rec.interval = ivl;
            for u in nested.edge(e).unwrap().edgeuses.clone() {
                nested.edgeuse_mut(u).unwrap().uv_trim_curve = None;
            }
        }
        // Keep hole #14's UV trims while hole #15 rebuilds inside it.
        let _ = Axis2Placement::IDENTITY;
        check_both(&nested, false, "hole 15 nested inside hole 14");

        // 4. Non-finite UV trim control point on hole #14 (forces unbounded hull) with hole #15
        //    still nested inside hole #14 -> both indexed & unindexed agree.
        let mut with_nan = nested.clone_standing_for_self().unwrap();
        crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut with_nan).unwrap();
        let eu14 = loopuse::loop_edgeuses(&with_nan, loops[14]).unwrap()[0];
        if let Some(trim) = with_nan.edgeuse_mut(eu14).unwrap().uv_trim_curve.as_mut() {
            if let crate::curve::curve::CurveKind::BSpline(bs) = trim.kind_mut() {
                if let Some(nurb) = bs.nurb.as_mut() {
                    if let Some(cp) = nurb.cpts_mut().first_mut() {
                        cp.x = f64::NAN;
                    }
                }
            }
        }
        let k_fast = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let mut b_fast = with_nan.clone_standing_for_self().unwrap();
        let r_fast = assert_test_face37(&k_fast, &mut b_fast, f).unwrap();
        let k_full = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let mut b_full = with_nan.clone_standing_for_self().unwrap();
        let r_full = assert_test_face37(&k_full, &mut b_full, f).unwrap();
        assert_eq!(r_fast, r_full, "NaN hull parity");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
