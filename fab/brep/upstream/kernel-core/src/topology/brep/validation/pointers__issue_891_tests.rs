
    use super::*;
    use crate::curve::curve::{Curve, CurveKind};
    use crate::math::det;
    use crate::nurbs::b_spline_curve::p1::{
        BSplineCurve, BSplineCurveForm, CanonicalData, KnotType,
    };
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::surface::surface::Surface;

    /// A half circle of radius 1 about (30, 2) on a plane spanning 60 x 4 over
    /// [0,1]^2, starting at 35 degrees, as the exact rational trim: its polygon is
    /// square on the plane but folds back by about 170 degrees in (u, v).
    fn trim() -> Curve {
        let (cx, cy, r) = (30.0_f64, 2.0_f64, 1.0_f64);
        let point = |deg: f64, scale: f64| {
            let t = deg.to_radians();
            Vec3::new(
                (cx + scale * r * det::cos(t)) / 60.0,
                (cy + scale * r * det::sin(t)) / 4.0,
                0.0,
            )
        };
        let s = 2.0_f64.sqrt();
        let control = [
            point(35.0, 1.0),
            point(80.0, s),
            point(125.0, 1.0),
            point(170.0, s),
            point(215.0, 1.0),
        ];
        let w = 0.5_f64.sqrt();
        let curve = BSplineCurve::create_canonical(&CanonicalData {
            dim: 2,
            degree: 2,
            control_points: &control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 2, 3],
            knots: &[0.0, 0.5, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, w, 1.0, w, 1.0]),
            trim: None,
        })
        .unwrap();
        Curve::from(curve)
    }

    fn middle_control_point(c: &mut Curve) -> Vec3 {
        let CurveKind::BSpline(base) = c.kind_mut() else {
            panic!("a B-spline trim");
        };
        base.get_or_create_gw_nurb().unwrap().cpts_mut()[1].to_euclid()
    }

    /// The plain check takes the exact trim for a reversal and moves its second
    /// control point onto the chord; judged on the surface it is left as it is.
    #[test]
    fn issue_891_exact_trim_is_not_straightened() {
        let k = Kernel::default();
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(60.0, 0.0, 0.0),
                Vec3::new(0.0, 4.0, 0.0),
                Vec3::new(60.0, 4.0, 0.0),
            )
            .unwrap(),
        );

        let mut plain = trim();
        let before = middle_control_point(&mut plain);
        fix_reversed(&k, &mut plain).unwrap();
        assert_ne!(middle_control_point(&mut plain), before);

        let mut on_surface = trim();
        fix_reversed_on(&k, &mut on_surface, Some(&plane)).unwrap();
        assert_eq!(middle_control_point(&mut on_surface), before);
    }

    /// The reversal test reads before it writes: it says a fix is needed exactly where the
    /// fix moves a point (the plain test of the exact trim), not where the fix leaves the
    /// curve as it is (on its surface); with the memos off every curve is taken mutably.
    #[test]
    fn the_reversal_test_reads_before_it_writes() {
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(60.0, 0.0, 0.0),
                Vec3::new(0.0, 4.0, 0.0),
                Vec3::new(60.0, 4.0, 0.0),
            )
            .unwrap(),
        );
        assert!(reversed_needs_fix(&k, &trim(), None).unwrap());
        assert!(!reversed_needs_fix(&k, &trim(), Some(&plane)).unwrap());
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        assert!(reversed_needs_fix(&off, &trim(), Some(&plane)).unwrap());
    }

    /// A curve end off its vertex by more than the vertex's and the edge's tolerance fails
    /// as `EdgeEndOffVertex` with that gap and that tolerance, and `fix_tolerances` does
    /// not grow a vertex 100 tolerances or more away (review of #21132).
    #[test]
    fn an_edge_end_off_its_vertex_reports_the_gap_and_the_tolerance() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0)
            .unwrap();
        let e = b.edge_list()[0];
        let owner = b.owner_identity(EntityRef::Edge(e));
        let keys = move |_: EntityRef| owner;
        validate_geometry(&k, &mut b, e, false, &keys).unwrap();
        let v = b.edge(e).unwrap().vertices[0];
        let tolerance = b.vertex(v).unwrap().tolerance + b.edge(e).unwrap().tolerance;
        let gap = 0.25;
        let moved = b.vertex(v).unwrap().point + Vec3::new(0.0, 0.0, gap);
        b.vertex_mut(v).unwrap().point = moved;
        for fix in [false, true] {
            let e = validate_geometry(&k, &mut b, e, fix, &keys).unwrap_err();
            let Some(&crate::error::topology::TopologyFailure::EdgeEndOffVertex {
                distance,
                tolerance: exceeded,
            }) = e.topology_failure()
            else {
                panic!("{e:?}");
            };
            assert!((distance - gap).abs() < 1e-9, "{distance}");
            assert_eq!(exceeded, tolerance);
            assert!(distance > exceeded);
            assert_eq!(e.kind(), crate::error::ErrorKind::NotWithinTolerance);
            assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        }
    }

    #[test]
    fn vertex_ball_cannot_reach_a_separate_wire_edge() {
        use crate::curve::line::Line;
        use crate::geom::extent1d::Extent1d;
        use crate::topology::brep::p5::create_wire_edge_from_curve;
        use Curve;

        let mut k = Kernel::default();
        let mut body = Brep::new_with_infinite_region().unwrap();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        for y in [0.0, 1.0] {
            let line = Line::create_line_segment(
                3,
                Vec3::new(0.0, y, 0.0),
                Vec3::new(2.0, y, 0.0),
                Some(&interval),
            )
            .unwrap();
            create_wire_edge_from_curve(&mut k, &mut body, Curve::from(line), interval).unwrap();
        }
        let vertex = body.vertex_list()[0];
        let mut reports = Reports {
            array: None,
            failed: false,
        };
        // a body tolerance whose limit is 1000 / 1500, so both radii are between 1 x and 2 x it
        body.set_tolerance(1.0 / 1500.0);
        body.vertex_mut(vertex).unwrap().tolerance = 0.9;
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(!reports.failed);
        body.vertex_mut(vertex).unwrap().tolerance = 1.1;
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(reports.failed);
    }

    #[test]
    fn distinct_boundary_ids_in_the_edge_zones_are_local_neighbours() {
        use crate::curve::line::Line;
        use crate::geom::extent1d::Extent1d;
        use crate::topology::brep::p5::create_wire_edge_from_curve;
        use Curve;

        for gap in [0.0, 1.5e-5] {
            let mut k = Kernel::default();
            let mut body = Brep::new_with_infinite_region().unwrap();
            let interval = Extent1d::from_min_max(0.0, 1.0);
            let mut edges = Vec::new();
            for y in [0.0, gap] {
                let curve = Line::create_line_segment(
                    3,
                    Vec3::new(0.0, y, 0.0),
                    Vec3::new(2.0, y, 0.0),
                    Some(&interval),
                )
                .unwrap();
                edges.push(
                    create_wire_edge_from_curve(&mut k, &mut body, Curve::from(curve), interval)
                        .unwrap(),
                );
            }
            let v = edge::start_vertex(&body, edges[0]).unwrap().unwrap();
            let other = edge::start_vertex(&body, edges[1]).unwrap().unwrap();
            assert_ne!(v, other, "separate boundary records");
            body.vertex_mut(v).unwrap().tolerance = 4e-5;
            let local = vertex_neighbourhood_edges(&k, &body, v).unwrap();
            assert!(local.edges.contains(&edges[1]), "gap {gap}");
            let mut reports = Reports {
                array: None,
                failed: false,
            };
            check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
            assert!(!reports.failed, "gap {gap}");
        }
    }

    #[test]
    fn widening_a_vertex_does_not_expand_its_neighbourhood_to_the_opposite_face() {
        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let v = body.vertex_list()[0];
        let before = vertex_neighbourhood_edges(&k, &body, v).unwrap();
        body.vertex_mut(v).unwrap().tolerance = 2.0;
        let after = vertex_neighbourhood_edges(&k, &body, v).unwrap();
        assert_eq!(before.edges, after.edges);
        assert_eq!(after.edges.len(), 3, "only the three incident box edges");
        let mut reports = Reports {
            array: None,
            failed: false,
        };
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(reports.failed);
    }

    #[test]
    fn inconclusive_exclusion_queries_preserve_operational_errors() {
        let failed: Result<()> = Err(crate::SolidError::invalid_input(
            "vertex exclusion test",
            "the geometric query cannot evaluate its curve",
        ));
        assert_eq!(exclusion_probe(failed).unwrap(), None);
        assert_eq!(exclusion_probe(Ok(7)).unwrap(), Some(7));
        let cancelled: Result<()> = Err(crate::SolidError::cancelled("vertex exclusion test"));
        assert!(exclusion_probe(cancelled).unwrap_err().is_cancelled());
        let unported: Result<()> = Err(crate::SolidError::unported(
            "vertex exclusion test",
            "topology.brep.validation",
        ));
        assert!(exclusion_probe(unported)
            .unwrap_err()
            .is_unported_or_cancelled());
    }

    #[test]
    fn unevaluable_separate_curve_reports_each_uncertain_vertex_and_continues() {
        use crate::curve::line::Line;
        use crate::geom::extent1d::Extent1d;
        use crate::topology::brep::p5::create_wire_edge_from_curve;

        let mut k = Kernel::default();
        let mut body = Brep::new_with_infinite_region().unwrap();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let mut edges = Vec::new();
        for y in [0.0, 1.0, 2.0] {
            let line = Line::create_line_segment(
                3,
                Vec3::new(0.0, y, 0.0),
                Vec3::new(2.0, y, 0.0),
                Some(&interval),
            )
            .unwrap();
            edges.push(
                create_wire_edge_from_curve(&mut k, &mut body, Curve::from(line), interval)
                    .unwrap(),
            );
        }
        // A missing NURB gives a deterministic geometric query error. It must
        // yield an inconclusive-clearance finding, rather than abort the walk or
        // silently count the edge as clear of the other two wires' vertices.
        body.edge_mut(edges[0]).unwrap().curve = Some(Curve::from(BSplineCurve::new(3)));
        assert!(body
            .edge(edges[0])
            .unwrap()
            .curve
            .as_ref()
            .unwrap()
            .drop_point(
                &k,
                &interval,
                Vec3::new(0.0, 1.0, 0.0),
                None,
                body.tolerance(),
                None,
                SolverOperation::Minimize,
            )
            .is_err());
        // Only vertices at or past the ratio limit are decided by exclusion; give all a wide
        // ball that still clears the wires one unit apart.
        // The body tolerance makes the limit 0.4, so 0.5 is between 1 x and 2 x it.
        body.set_tolerance(4e-4);
        for v in body.vertex_list().to_vec() {
            body.vertex_mut(v).unwrap().tolerance = 0.5;
        }
        let expected: Vec<_> = body.vertex_list().iter().copied().skip(2).collect();
        let mut array = AssertArray::new();
        let mut reports = Reports {
            array: Some(&mut array),
            failed: false,
        };
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(reports.failed);
        for vertex in expected {
            let owner = super::super::object_info(&body, EntityRef::Vertex(vertex).into())
                .unwrap()
                .0;
            assert!(
                array.reports().iter().any(|report| {
                    report.owner == Some(owner)
                        && report.test_index == 82
                        && report.message.as_deref()
                            == Some("Cannot establish vertex clearance from a non-adjacent edge")
                }),
                "missing inconclusive finding for {vertex:?}"
            );
        }
    }

    #[test]
    fn incident_curve_end_touching_a_separate_face_interior_is_local() {
        use crate::curve::line::Line;
        use crate::geom::extent1d::Extent1d;
        use crate::topology::brep::p5::create_wire_edge_from_curve;

        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0)
                .unwrap();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        // Like a cone pole touching its cap, this curve endpoint meets the
        // interior of a face with separate topology, away from its boundary.
        let line = Line::create_line_segment(
            3,
            Vec3::new(0.0, 1.0, 1.5),
            Vec3::new(-1.0, 1.0, 1.5),
            Some(&interval),
        )
        .unwrap();
        let wire =
            create_wire_edge_from_curve(&mut k, &mut body, Curve::from(line), interval).unwrap();
        let vertex = edge::start_vertex(&body, wire).unwrap().unwrap();
        let mut reports = Reports {
            array: None,
            failed: false,
        };
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(!reports.failed, "the fixed curve endpoint meets the face");

        // Widening the vertex cannot make the opposite x=1 face adjacent:
        // the incident curve endpoint stays at x=0 with its original edge zone.
        body.vertex_mut(vertex).unwrap().tolerance = 2.0;
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(reports.failed, "the ball reaches a separate opposite face");
    }

    fn key(e: EntityRef) -> crate::geom::object::ObjectRef {
        let (type_code, kind, i) = match e {
            EntityRef::Brep(x) => (16011, 0, x.index()),
            EntityRef::Region(x) => (16012, 1, x.index()),
            EntityRef::Shell(x) => (16013, 2, x.index()),
            EntityRef::Faceuse(x) => (16022, 3, x.index()),
            EntityRef::Face(x) => (16002, 4, x.index()),
            EntityRef::Loopuse(x) => (16004, 5, x.index()),
            EntityRef::Loop(x) => (16003, 6, x.index()),
            EntityRef::Edgeuse(x) => (16005, 7, x.index()),
            EntityRef::Edge(x) => (16016, 8, x.index()),
            EntityRef::Vertexuse(x) => (16006, 9, x.index()),
            EntityRef::Vertex(x) => (16021, 10, x.index()),
        };
        crate::geom::object::ObjectRef {
            type_code,
            key: crate::geom::attribute::ObjectKey(1 + (kind << 32) + u64::from(i)),
        }
    }

    /// A one-face B-rep on the 60 x 4 plane over [0,1]^2 bounded by the exact
    /// half circle trim of [`trim`] and the chord closing it, made through
    /// `MakeFaceWithCurves` from its UV curves.
    fn half_disc(k: &mut Kernel) -> Brep {
        half_disc_impl(k, true)
    }

    /// [`half_disc`] as `MakeFaceWithCurves` leaves it: every edge use untrimmed.
    fn half_disc_without_trims(k: &mut Kernel) -> Brep {
        half_disc_impl(k, false)
    }

    fn half_disc_impl(k: &mut Kernel, arc_trims: bool) -> Brep {
        use crate::geom::attribute::AttributeStore;
        use crate::topology::brep::p7::{make_face_with_curves, FaceCurvesInput};
        use crate::topology::edge as ed;
        use crate::topology::Region;
        let plane = Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(60.0, 0.0, 0.0),
                Vec3::new(0.0, 4.0, 0.0),
                Vec3::new(60.0, 4.0, 0.0),
            )
            .unwrap(),
        );
        let arc = trim();
        let ends = arc.ends(k).unwrap();
        let chord = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 2,
                degree: 1,
                control_points: &[ends.end, ends.start],
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[2, 2],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let mut b = Brep::new();
        let region = b
            .add_region_record(Region {
                in_brep: true,
                ..Region::default()
            })
            .unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = ed::NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &key,
        };
        let face_key = |f: FaceId| key(EntityRef::Face(f));
        b.set_infinite_region(Some(region));
        let made = make_face_with_curves(
            k,
            &mut b,
            None,
            FaceCurvesInput {
                loops: vec![2],
                uv_curves: Some(vec![arc.clone(), chord]),
                orientations: vec![OrientType::Same, OrientType::Same],
                ..Default::default()
            },
            plane,
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
            OrientType::Same,
            None,
            &face_key,
            &mut env,
        )
        .unwrap();
        assert!(made.face.is_some());
        if arc_trims {
            // MakeFaceWithCurves leaves the trims unset: give the arc's face edge uses
            // the exact trim (the edge whose middle is 1 from the circle's centre)
            for e in b.edge_list().to_vec() {
                let ivl = b.edge(e).unwrap().interval;
                let mid = b.edge(e).unwrap().curve.as_ref().unwrap();
                let mid = mid
                    .evaluate_point(k, 0.5 * (ivl.min() + ivl.max()))
                    .unwrap();
                if (mid.distance(Vec3::new(30.0, 2.0, 0.0)) - 1.0).abs() > 1e-9 {
                    continue;
                }
                for eu in b.edge(e).unwrap().edgeuses.clone() {
                    if eu1::face(&b, eu).unwrap().is_some() {
                        b.edgeuse_mut(eu).unwrap().uv_trim_curve = Some(arc.clone());
                    }
                }
            }
        }
        b
    }

    /// The middle control points of the B-rep's rational UV trims.
    fn rational_trim_middles(b: &mut Brep) -> Vec<Vec3> {
        let mut out = Vec::new();
        for e in b.edge_list().to_vec() {
            for eu in b.edge(e).unwrap().edgeuses.clone() {
                if let Some(t) = b.edgeuse_mut(eu).unwrap().uv_trim_curve.as_mut() {
                    let CurveKind::BSpline(base) = t.kind_mut() else {
                        continue;
                    };
                    let nurb = base.get_or_create_gw_nurb().unwrap();
                    if nurb.cpts().len() == 5 {
                        out.push(nurb.cpts()[1].to_euclid());
                    }
                }
            }
        }
        out
    }

    /// `ValidatePointers` on [`half_disc`]: its status and the arc trims' middle
    /// control points before and after.
    fn validate_half_disc() -> (PointerCheck, Vec<Vec3>, Vec<Vec3>) {
        let mut k = Kernel::default();
        let mut b = half_disc(&mut k);
        let before = rational_trim_middles(&mut b);
        let mut reports = AssertArray::new();
        let status = validate_pointers(&k, &mut b, Some(&mut reports), 2, true, &key).unwrap();
        assert!(reports.is_empty(), "{:?}", reports.reports());
        (status, before, rational_trim_middles(&mut b))
    }

    /// WR-406 (tangency-labs/solidcore#891) through the Kernel: `ValidatePointers`
    /// judges the exact half circle trim's end turns on the face's 60 x 4 plane and
    /// leaves it exact, where upstream judges them in raw (u, v), takes the trim for a
    /// reversal and moves its second control point onto the chord.
    #[test]
    fn issue_891_kernel_fix_keeps_the_exact_trim() {
        let (status, before, after) = validate_half_disc();
        assert_eq!(status, PointerCheck::Passed);
        assert_eq!(before.len(), 2);
        assert_eq!(after, before);
        assert_eq!(after[0], middle_control_point(&mut trim()));
    }

    /// A curve-on-surface edge has no certified box: its approximation's gap from the curve is
    /// measured at sample points (and forced passes keep spans out of tolerance), so its box
    /// bounds nothing, and even a ball far from it counts as reaching.
    #[test]
    fn a_curve_on_surface_has_no_certified_box_and_counts_as_reaching() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        use crate::nurbs::nurbs_crv::allocate_nurb_curve;
        use crate::primitive::api_primitives::create_cylinder_surface;

        let k = Kernel::default();
        let mut uv = allocate_nurb_curve(1, 1, 3).unwrap();
        for (p, (x, y)) in uv.cpts_mut().iter_mut().zip([(10.0, 0.2), (190.0, 0.8)]) {
            p.x = x;
            p.y = y;
            p.z = f64::MAX;
            p.w = -f64::MAX;
        }
        uv.knots_mut().copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        let uv = Curve::from(BSplineCurve::from_nurb(uv, 1, false));
        let cylinder = create_cylinder_surface(&k, Vec3::ZERO, 1.0, 1.0).unwrap();
        let on = CrvOnSurf::new(&k, uv, Surface::from(cylinder), None, 3).unwrap();
        let curve = Curve::from(on);
        let interval = curve.natural_interval();
        assert_eq!(curve.certified_bounding_box(&k, &interval).unwrap(), None);
        let far = Vec3::new(100.0, 100.0, 100.0);
        assert!(!curve_clears(&k, &curve, &interval, 1e-5, far, 0.1).unwrap());
    }

    /// A curve whose only box is the base class's sampled one (here an iso curve) proves no
    /// clearance, so even a ball far from it counts as reaching.
    #[test]
    fn a_curve_with_only_a_sampled_box_counts_as_reaching() {
        use crate::curve::iso_curve::IsoCurve;
        use crate::nurbs::b_spline_surface::p1::SurfParamType;

        let k = Kernel::default();
        let patch = BSplineSurface::create_bilinear_surface(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0),
        )
        .unwrap();
        let curve = Curve::from(IsoCurve::new(patch, SurfParamType::U, 0.5, false, true));
        let interval = curve.natural_interval();
        assert_eq!(curve.certified_bounding_box(&k, &interval).unwrap(), None);
        let far = Vec3::new(100.0, 100.0, 100.0);
        assert!(!curve_clears(&k, &curve, &interval, 1e-5, far, 0.1).unwrap());
    }

    /// The wall of a cylinder of radius 2 from z = 0 to 3, and its top rim with its interval.
    fn cylinder_wall_and_top_rim(k: &mut Kernel) -> (Surface, Extent2d, Curve, Extent1d) {
        let b = crate::primitive::api_primitives::create_cylinder(k, Vec3::ZERO, 2.0, 3.0).unwrap();
        let wall = b
            .face_list()
            .iter()
            .map(|&f| b.face(f).unwrap())
            .find(|face| !matches!(face.surface.as_ref().unwrap().kind(), SurfaceKind::Plane(_)))
            .unwrap();
        let surface = wall
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let rim = b
            .edge_list()
            .iter()
            .map(|&e| b.edge(e).unwrap())
            .find(|edge| {
                let curve = edge.curve.as_ref().unwrap();
                matches!(curve.kind(), CurveKind::Ellipse(_))
                    && curve.evaluate_point(k, edge.interval.min()).unwrap().z == 3.0
            })
            .unwrap();
        (
            surface,
            wall.uv_domain,
            rim.curve.clone().unwrap(),
            rim.interval,
        )
    }

    /// A point on a cylinder's axis lies inside the box of the wall's control net, 2 from the
    /// wall: the proof by boxes reaches the answer by splitting the wall, clear for a ball of
    /// radius 1, not clear for one of 2.1 (which does reach it).
    #[test]
    fn a_ball_on_the_axis_of_a_round_wall_is_proved_clear_of_the_wall() {
        let mut k = Kernel::default();
        let (wall, domain, _, _) = cylinder_wall_and_top_rim(&mut k);
        let on_axis = Vec3::new(0.0, 0.0, 1.5);
        let whole = wall
            .calculate_bounding_box(&k, &domain, [true, false, false], true)
            .unwrap()
            .normal_box
            .unwrap();
        assert_eq!(box_distance(&whole, on_axis), 0.0);
        assert!(surface_clears(&k, &wall, &domain, 1e-5, on_axis, 1.0).unwrap());
        assert!(!surface_clears(&k, &wall, &domain, 1e-5, on_axis, 2.1).unwrap());
    }

    /// The same for a circle: its centre is a corner of the box of each quarter's control
    /// points, 2 from the circle. A ball there of radius 1.9 is clear of the rim, one of 2.1 is
    /// not.
    #[test]
    fn a_ball_at_the_centre_of_a_rim_is_proved_clear_of_the_rim() {
        let mut k = Kernel::default();
        let (_, _, rim, interval) = cylinder_wall_and_top_rim(&mut k);
        let centre = Vec3::new(0.0, 0.0, 3.0);
        let whole = rim.certified_bounding_box(&k, &interval).unwrap().unwrap();
        assert_eq!(box_distance(&whole, centre), 0.0);
        assert!(curve_clears(&k, &rim, &interval, 1e-5, centre, 1.9).unwrap());
        assert!(!curve_clears(&k, &rim, &interval, 1e-5, centre, 2.1).unwrap());
    }

    /// A surface kind with no certified box of a cell (here an offset surface, which is not its
    /// base's control net) is proved clear by its own box or not at all.
    #[test]
    fn a_surface_without_a_cell_box_is_clear_only_by_its_whole_box() {
        let mut k = Kernel::default();
        let (wall, domain, _, _) = cylinder_wall_and_top_rim(&mut k);
        let offset =
            crate::surface::surface::p1::base_create_offset_surface(&k, &wall, 0.5).unwrap();
        assert_eq!(offset.certified_bounding_box(&k, &domain).unwrap(), None);
        let on_axis = Vec3::new(0.0, 0.0, 1.5);
        assert!(!surface_clears(&k, &offset, &domain, 1e-5, on_axis, 1.0).unwrap());
        let far = Vec3::new(100.0, 100.0, 100.0);
        assert!(surface_clears(&k, &offset, &domain, 1e-5, far, 1.0).unwrap());
    }

    /// A round wall of radius 2 and length 100 about the z axis, and a ball whose centre lies
    /// 0.01 outside it halfway along: one of radius 0.009 is clear of the wall by 0.001, one of
    /// 0.011 reaches it. In place the wall's own box proves the first (the centre lies past the
    /// box's side). Turned 37 degrees about x and moved, the wall and the ball are the same, so
    /// the proof must give the same answers. Turned, the boxes of cells long along the tube are
    /// wide until their length is cut; halving each cell across its circumference as well (four
    /// cells for every one) ran out of boxes, and the clear ball counted as reaching.
    #[test]
    fn a_ball_clear_of_a_long_round_wall_stays_clear_when_both_are_turned_and_moved() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Vec3::ZERO, 2.0, 100.0)
            .unwrap();
        let face = b
            .face_list()
            .iter()
            .map(|&f| b.face(f).unwrap())
            .find(|face| !matches!(face.surface.as_ref().unwrap().kind(), SurfaceKind::Plane(_)))
            .unwrap();
        let domain = face.uv_domain;
        let wall = face
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let centre = Vec3::new(0.0, 2.01, 50.0);
        let turn = 37.0_f64.to_radians();
        let place = crate::geom::axis2_placement::Axis2Placement::new(
            Vec3::new(12.3, -45.6, 78.9),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, det::cos(turn), det::sin(turn)),
        );
        let mut moved = wall.clone();
        moved.transform(&k, &place, None).unwrap();
        // The motion is rigid and moves the wall with the centre: each wall point goes where
        // the placement takes it.
        let (lo, hi) = (domain.min(), domain.max());
        for uv in [
            Point2::new(lo.x, lo.y),
            Point2::new(0.5 * (lo.x + hi.x), 0.5 * (lo.y + hi.y)),
            Point2::new(hi.x, hi.y),
        ] {
            let there = place.transform_point(wall.evaluate_point(&k, uv).unwrap());
            assert!(moved.evaluate_point(&k, uv).unwrap().distance(there) < 1e-12);
        }
        let moved_centre = place.transform_point(centre);
        assert!(surface_clears(&k, &wall, &domain, 1e-5, centre, 0.009).unwrap());
        assert!(!surface_clears(&k, &wall, &domain, 1e-5, centre, 0.011).unwrap());
        assert!(
            surface_clears(&k, &moved, &domain, 1e-5, moved_centre, 0.009).unwrap(),
            "the turned wall is 0.01 from the ball's centre, 0.001 past its radius"
        );
        assert!(!surface_clears(&k, &moved, &domain, 1e-5, moved_centre, 0.011).unwrap());
    }

    /// A flat strip wound `turns` times round the z axis, from radius 3.5 to 4.5, rising `pitch`
    /// a turn: a cubic B-spline along the turns (16 control points a turn, on the helix through
    /// them, z rising by the same step each) and linear across. Its domain is the unit square,
    /// u across and v along. Where the turns are clear of its clamped ends, the strip passes
    /// angle 0 at the heights of its control points there, `pitch` apart.
    fn helical_strip(turns: usize, pitch: f64) -> (Surface, Extent2d) {
        use crate::nurbs::math::{CPoint, NOW};
        let per_turn = 16_usize;
        let count = turns * per_turn + 1;
        let row = |radius: f64| -> Vec<CPoint> {
            (0..count)
                .map(|j| {
                    let a = std::f64::consts::TAU * j as f64 / per_turn as f64;
                    let z = pitch * j as f64 / per_turn as f64;
                    CPoint::new(radius * det::cos(a), radius * det::sin(a), z, NOW)
                })
                .collect()
        };
        let mut v = vec![0.0; 4];
        let spans = count - 3;
        v.extend((1..spans).map(|i| i as f64 / spans as f64));
        v.extend([1.0; 4]);
        let nurb = crate::nurbs::srf_basic::Surface::new(
            vec![row(3.5), row(4.5)],
            1,
            3,
            vec![0.0, 0.0, 1.0, 1.0],
            v,
        )
        .unwrap();
        (
            Surface::from(BSplineSurface::from_nurb(nurb, false)),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        )
    }

    /// The helical strip of [`helical_strip`], 32 turns 0.01 apart and 1 wide, and a ball
    /// centred at radius 4 halfway between its two middle turns: the strip passes 0.005 below
    /// and above it (flat to within its rise, 0.01 a turn of 22). A ball of radius 0.004 is
    /// clear, one of 0.006 reaches. A cell of many turns is far longer along them (some 25 a
    /// turn) than across (1); cut in four, half its cuts go across, and the cells near the ball
    /// double at each level until the boxes run out.
    #[test]
    fn a_ball_between_the_turns_of_a_helical_strip_is_proved_clear_of_it() {
        let k = Kernel::default();
        let pitch = 0.01;
        let (strip, domain) = helical_strip(32, pitch);
        let centre = Vec3::new(4.0, 0.0, 16.5 * pitch);
        assert!(surface_clears(&k, &strip, &domain, 1e-5, centre, 0.004).unwrap());
        assert!(!surface_clears(&k, &strip, &domain, 1e-5, centre, 0.006).unwrap());
    }

    /// WR-446 (`WR-446`):
    /// the public `validate_pointers` must not make UV trim curves. [`half_disc`]
    /// starts with only the arc's exact trim, so upstream's check evaluates the
    /// clockwise chord edge use in UV space and creates its trim. The port makes none,
    /// keeping the status, the reports and the existing arc trims as they were.
    mod wr446_tests {
        use super::*;

        /// Every edge use that owns a UV trim curve (the `OrientType::Same` member of a
        /// mated pair), by typed id.
        fn trimmed_edgeuses(b: &Brep) -> Vec<EdgeuseId> {
            b.edgeuses()
                .iter()
                .filter(|(_, eu)| eu.uv_trim_curve.is_some())
                .map(|(id, _)| id)
                .collect()
        }

        /// Whether the edge use has a trim through the public getter, which reads its
        /// mate's slot when the edge use itself holds none.
        fn has_trim(b: &Brep, eu: EdgeuseId) -> bool {
            eu1::uv_trim_curve(b, eu).unwrap().0.is_some()
        }

        /// The edge uses of the chord: the edges whose middle is not 1 from the half
        /// circle's centre (30, 2, 0) on the 60 x 4 plane.
        fn chord_edgeuses(k: &Kernel, b: &Brep) -> Vec<EdgeuseId> {
            let mut out = Vec::new();
            for e in b.edge_list().to_vec() {
                let edge = b.edge(e).unwrap();
                let Some(curve) = edge.curve.as_ref() else {
                    continue;
                };
                let mid = curve
                    .evaluate_point(k, 0.5 * (edge.interval.min() + edge.interval.max()))
                    .unwrap();
                let is_arc = (mid.distance(Vec3::new(30.0, 2.0, 0.0)) - 1.0).abs() <= 1e-9;
                if !is_arc {
                    out.extend(edge.edgeuses.iter().copied());
                }
            }
            out
        }

        /// Nine finite evaluations of an existing UV trim (through the public getter,
        /// which resolves the mate's slot for an edge use that holds none).
        fn trim_samples(k: &Kernel, b: &Brep, eu: EdgeuseId) -> Vec<Vec3> {
            let (trim, _) = eu1::uv_trim_curve(b, eu).unwrap();
            let trim = trim.unwrap();
            let ivl = trim.natural_interval();
            (0..=8)
                .map(|i| {
                    let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 8.0;
                    trim.evaluate_point(k, t).unwrap()
                })
                .collect()
        }

        type ReversalRun = (PointerCheck, Vec<EdgeuseId>, Vec<(EdgeuseId, Vec<Vec3>)>);

        struct Run {
            status: PointerCheck,
            before: Vec<EdgeuseId>,
            after: Vec<EdgeuseId>,
            arc_before: Vec<(EdgeuseId, Vec<Vec3>)>,
            arc_after: Vec<(EdgeuseId, Vec<Vec3>)>,
        }

        /// One `validate_pointers` run on a fresh [`half_disc`].
        fn run() -> Run {
            let mut k = Kernel::default();
            let mut b = half_disc(&mut k);
            let before = trimmed_edgeuses(&b);
            let arc_before = before
                .iter()
                .map(|&eu| (eu, trim_samples(&k, &b, eu)))
                .collect();
            let mut reports = AssertArray::new();
            let status = validate_pointers(&k, &mut b, Some(&mut reports), 2, true, &key).unwrap();
            assert!(reports.is_empty(), "{:?}", reports.reports());
            let after = trimmed_edgeuses(&b);
            let arc_after = before
                .iter()
                .map(|&eu| (eu, trim_samples(&k, &b, eu)))
                .collect();
            Run {
                status,
                before,
                after,
                arc_before,
                arc_after,
            }
        }

        #[test]
        fn wr446_validation_does_not_make_uv_trims() {
            // Witness: the fixture really starts with the chord's trim missing.
            let mut k = Kernel::default();
            let b = half_disc(&mut k);
            let initial = trimmed_edgeuses(&b);
            let chord = chord_edgeuses(&k, &b);
            assert!(!chord.is_empty(), "no chord edge use in the fixture");
            assert!(!initial.is_empty(), "the fixture starts with no trim");
            for eu in &chord {
                assert!(
                    !initial.contains(eu),
                    "the chord edge use {eu:?} already has a trim; the fixture does not witness creation"
                );
            }

            let no_new = run();
            assert_eq!(no_new.status, PointerCheck::Passed);

            // No chord trim is made, and nothing present is removed.
            assert_eq!(
                no_new.before, no_new.after,
                "the check created or removed a UV trim"
            );
            assert!(no_new.after.iter().all(|id| !chord.contains(id)));

            // The existing arc trims are left as they were.
            assert_eq!(no_new.arc_before, no_new.arc_after);
        }

        /// Provide every edge use's trim through the public evaluator once, as setup.
        fn give_every_edgeuse_a_trim(k: &Kernel, b: &mut Brep) {
            let ids: Vec<_> = b.edgeuses().iter().map(|(id, _)| id).collect();
            for eu in ids {
                if !has_trim(b, eu) {
                    eu3::normalized_evaluate(k, b, eu, 0.0, true, false, true).unwrap();
                }
            }
        }

        fn all_present_run() -> ReversalRun {
            let mut k = Kernel::default();
            let mut b = half_disc(&mut k);
            give_every_edgeuse_a_trim(&k, &mut b);
            let all: Vec<_> = b.edgeuses().iter().map(|(id, _)| id).collect();
            for eu in &all {
                assert!(has_trim(&b, *eu), "edge use {eu:?} has no trim");
            }
            let raw_before = trimmed_edgeuses(&b);
            let geometry_before: Vec<_> = raw_before
                .iter()
                .map(|&eu| (eu, trim_samples(&k, &b, eu)))
                .collect();
            let mut reports = AssertArray::new();
            let status = validate_pointers(&k, &mut b, Some(&mut reports), 2, true, &key).unwrap();
            assert!(reports.is_empty(), "{:?}", reports.reports());
            let after_ids = trimmed_edgeuses(&b);
            assert_eq!(after_ids, raw_before, "the check changed the stored trims");
            let after: Vec<_> = after_ids
                .iter()
                .map(|&eu| (eu, trim_samples(&k, &b, eu)))
                .collect();
            assert_eq!(
                after, geometry_before,
                "the check changed the trim geometry"
            );
            (status, after_ids, after)
        }

        /// With every edge use already trimmed the check has no missing neighbour trim
        /// to make: it succeeds and keeps the stored trims and their geometry (asserted
        /// in the run). Two runs give the same status, topology and trim geometry.
        #[test]
        fn wr446_all_trims_present_is_inert() {
            let (s0, t0, g0) = all_present_run();
            let (s1, t1, g1) = all_present_run();
            assert_eq!(s0, PointerCheck::Passed);
            assert_eq!(s0, s1);
            assert_eq!(t0, t1);
            assert_eq!(g0, g1);
        }

        /// With no UV trim at all `sm_CheckEdgeuseGeometry` returns at its first test
        /// and makes no trim.
        #[test]
        fn wr446_no_trims_is_unchanged() {
            let mut k = Kernel::default();
            let mut b = half_disc_without_trims(&mut k);
            assert!(trimmed_edgeuses(&b).is_empty());
            let before = b.edgeuses().iter().count();
            let mut reports = AssertArray::new();
            let status = validate_pointers(&k, &mut b, Some(&mut reports), 2, true, &key).unwrap();
            assert_eq!(status, PointerCheck::Passed);
            assert!(reports.is_empty(), "{:?}", reports.reports());
            assert!(
                trimmed_edgeuses(&b).is_empty(),
                "the check made a trim with no witness"
            );
            assert_eq!(b.edgeuses().iter().count(), before);
        }
    }

    #[test]
    fn spatial_index_wide_vertex_clearance_passes_clear_and_catches_reaching() {
        use crate::curve::line::Line;
        use crate::topology::brep::p5::create_wire_edge_from_curve;

        let mut k = Kernel::default();
        let mut body =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 4.0, 4.0, 4.0)
                .unwrap();
        // Add 10 separated wire edges spaced along y so the SpatialIndex builds a multi-node tree.
        let interval = Extent1d::from_min_max(0.0, 1.0);
        for i in 0..10u32 {
            let y = 10.0 + f64::from(i) * 3.0;
            let line = Line::create_line_segment(
                3,
                Vec3::new(0.0, y, 0.0),
                Vec3::new(2.0, y, 0.0),
                Some(&interval),
            )
            .unwrap();
            create_wire_edge_from_curve(&mut k, &mut body, Curve::from(line), interval).unwrap();
        }
        // Body tolerance 5e-4 -> wide_vertex_limit is 0.5, GROWTH_PAST_RATIO * limit is 1.0.
        body.set_tolerance(5e-4);
        let all_vertices = body.vertex_list().to_vec();
        for &v in &all_vertices {
            body.vertex_mut(v).unwrap().tolerance = 0.75;
        }
        let mut array = AssertArray::new();
        let mut reports = Reports {
            array: Some(&mut array),
            failed: false,
        };
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(
            !reports.failed,
            "clear wide vertices should pass: {:?}",
            array.reports()
        );

        // Add a separate wire edge 0.5 units from box vertex (0, 0, 0) so only that wide vertex
        // reaches it.
        let near = Line::create_line_segment(
            3,
            Vec3::new(-0.5, 0.0, 0.0),
            Vec3::new(-0.5, 0.0, 1.0),
            Some(&interval),
        )
        .unwrap();
        create_wire_edge_from_curve(&mut k, &mut body, Curve::from(near), interval).unwrap();
        let mut array = AssertArray::new();
        let mut reports = Reports {
            array: Some(&mut array),
            failed: false,
        };
        check_vertex_exclusion(&k, &mut body, &mut reports).unwrap();
        assert!(reports.failed);
        assert!(
            array.reports().iter().any(|report| report.test_index == 82),
            "expected Test #82 clearance failure: {:?}",
            array.reports()
        );
    }

    #[test]
    fn edge_tube_clears_curved_face_whose_whole_box_overlaps_edge() {
        use crate::curve::line::Line;

        let mut k = Kernel::default();
        let cyl = crate::primitive::api_primitives::create_cylinder(&mut k, Vec3::ZERO, 10.0, 10.0)
            .unwrap();
        let cyl_face = cyl
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                matches!(
                    cyl.face(f).unwrap().surface.as_ref().unwrap().kind(),
                    SurfaceKind::Cone(_)
                )
            })
            .expect("cylindrical face");
        let face = cyl.face(cyl_face).unwrap();
        let surface = face
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let obstacle = Obstacle::Face {
            surface: &surface,
            domain: face.uv_domain,
            zone: tol::zone_tol3d(&k, face.tolerance),
        };
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let line = Line::create_line_segment(
            3,
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 9.0),
            Some(&interval),
        )
        .unwrap();
        let curve = Curve::from(line);
        assert!(
            tube_clears_with(&k, &curve, &interval, &obstacle, 0.05, true).unwrap(),
            "axis line is 10 mm from cylinder wall and must clear 0.05 mm tube"
        );
        assert!(
            !tube_clears_with(&k, &curve, &interval, &obstacle, 10.5, true).unwrap(),
            "10.5 mm tube must reach cylinder wall"
        );
    }

    /// The tube of a straight edge 2 long, parallel to a round wall of radius 2 and length 100
    /// and 0.1 outside it halfway along: a tube of radius 0.05 is clear of the wall, one of 0.11
    /// reaches it. In place the wall's cells lie along the axes and the proof (with the wall's
    /// own cell boxes, as tolerance healing asks it) clears the first; turned 37 degrees about
    /// x and moved with the wall, the same pieces of the wall must be halved along its length,
    /// not across it as well, for the proof to end within its pairs.
    #[test]
    fn an_edge_tube_clear_of_a_long_round_wall_stays_clear_when_both_are_turned_and_moved() {
        use crate::curve::line::Line;

        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_cylinder(&mut k, Vec3::ZERO, 2.0, 100.0)
            .unwrap();
        let face = b
            .face_list()
            .iter()
            .map(|&f| b.face(f).unwrap())
            .find(|face| !matches!(face.surface.as_ref().unwrap().kind(), SurfaceKind::Plane(_)))
            .unwrap();
        let domain = face.uv_domain;
        let wall = face
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let interval = Extent1d::from_min_max(0.0, 1.0);
        for turn in [0.0_f64, 37.0] {
            let t = turn.to_radians();
            let place = crate::geom::axis2_placement::Axis2Placement::new(
                Vec3::new(12.3, -45.6, 78.9),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, det::cos(t), det::sin(t)),
            );
            let mut moved = wall.clone();
            moved.transform(&k, &place, None).unwrap();
            let line = Line::create_line_segment(
                3,
                place.transform_point(Vec3::new(0.0, 2.1, 49.0)),
                place.transform_point(Vec3::new(0.0, 2.1, 51.0)),
                Some(&interval),
            )
            .unwrap();
            let curve = Curve::from(line);
            let obstacle = Obstacle::Face {
                surface: &moved,
                domain,
                zone: tol::zone_tol3d(&k, 1e-5),
            };
            assert!(
                tube_clears_with(&k, &curve, &interval, &obstacle, 0.05, true).unwrap(),
                "turned {turn} degrees, the edge is 0.1 from the wall, 0.05 past the tube"
            );
            assert!(!tube_clears_with(&k, &curve, &interval, &obstacle, 0.11, true).unwrap());
        }
    }

    #[test]
    fn edge_tube_clears_planar_face_when_edge_sits_outside_trims_and_catches_interior() {
        use crate::curve::line::Line;
        use crate::topology::brep::p5::create_wire_edge_from_curve;

        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let bottom = b
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                let face = b.face(f).unwrap();
                let s = face.surface.as_ref().unwrap();
                if !matches!(s.kind(), SurfaceKind::Plane(_)) {
                    return false;
                }
                let o = s.evaluate_point(&k, Point2::ZERO).unwrap();
                let du = s.evaluate_point(&k, Point2::new(1.0, 0.0)).unwrap() - o;
                let dv = s.evaluate_point(&k, Point2::new(0.0, 1.0)).unwrap() - o;
                let n = du.cross(dv);
                let nl = n.length();
                nl > 0.0 && (n.z / nl).abs() > 0.99 && o.z < 0.0 + 1e-6
            })
            .expect("bottom horizontal planar face");
        crate::topology::face::p3::create_uv_trim_curves(&k, &mut b, bottom, false, None).unwrap();
        let verts = crate::topology::face::p4::vertices(&b, bottom, None, false, None).unwrap();
        let (mut xmin, mut xmax) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut z0 = 0.0;
        for v in verts {
            let p = b.vertex(v).unwrap().point;
            xmin = xmin.min(p.x);
            xmax = xmax.max(p.x);
            ymin = ymin.min(p.y);
            ymax = ymax.max(p.y);
            z0 = p.z;
        }
        let dom = b.face(bottom).unwrap().uv_domain;
        let widened = Extent2d::from_bounds(
            dom.min().x - 20.0,
            dom.min().y - 20.0,
            dom.max().x + 20.0,
            dom.max().y + 20.0,
        );
        {
            let face_mut = b.face_mut(bottom).unwrap();
            face_mut.uv_domain = widened;
            let s = face_mut.surface.as_mut().unwrap();
            if let SurfaceKind::Plane(p) = s.kind() {
                let mut p = p.clone();
                p.adjust_step_uv_domain(&widened).unwrap();
                *s = Surface::from(p);
            }
        }

        let interval = Extent1d::from_min_max(0.0, 1.0);
        let add_wire = |k: &mut Kernel, b: &mut Brep, p0: Vec3, p1: Vec3| {
            let line = Line::create_line_segment(3, p0, p1, Some(&interval)).unwrap();
            let e = create_wire_edge_from_curve(k, b, Curve::from(line), interval).unwrap();
            b.edge_mut(e).unwrap().tolerance = 0.01;
            e
        };
        let y_mid = 0.5 * (ymin + ymax);
        let e_ext = add_wire(
            &mut k,
            &mut b,
            Vec3::new(xmin - 5.0, ymin + 1.0, z0 + 0.001),
            Vec3::new(xmin - 5.0, ymax - 1.0, z0 + 0.001),
        );
        let e_int = add_wire(
            &mut k,
            &mut b,
            Vec3::new(0.5 * (xmin + xmax), ymin + 1.0, z0 + 0.001),
            Vec3::new(0.5 * (xmin + xmax), y_mid - 1.0, z0 + 0.001),
        );
        let e_cross = add_wire(
            &mut k,
            &mut b,
            Vec3::new(xmin - 3.0, ymax - 1.0, z0 + 0.001),
            Vec3::new(0.5 * (xmin + xmax), ymax - 1.0, z0 + 0.001),
        );

        let surf = b
            .face(bottom)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone_for_evaluation()
            .unwrap();
        let obstacle = Obstacle::Face {
            surface: &surf,
            domain: widened,
            zone: tol::zone_tol3d(&k, b.face(bottom).unwrap().tolerance),
        };
        let ext_curve = b.edge(e_ext).unwrap().curve.clone().unwrap();
        assert!(
            !tube_clears_with(&k, &ext_curve, &interval, &obstacle, 0.01, true).unwrap(),
            "untrimmed widened domain must overlap e_ext so planar_trimmed_face_clears runs"
        );
        assert!(
            !edge_tube_reaches_trimmed(&k, &mut b, e_ext).unwrap(),
            "exterior wire edge outside trims must clear bottom face"
        );
        assert!(
            edge_tube_reaches_trimmed(&k, &mut b, e_int).unwrap(),
            "interior wire edge inside trims must reach bottom face"
        );
        let cross_curve = b.edge(e_cross).unwrap().curve.clone().unwrap();
        assert!(
            !planar_trimmed_face_clears(&k, &mut b, bottom, &surf, &cross_curve, &interval, 0.01)
                .unwrap(),
            "crossing wire edge must fail planar_trimmed_face_clears against bottom face directly"
        );
        assert!(
            edge_tube_reaches_trimmed(&k, &mut b, e_cross).unwrap(),
            "crossing wire edge must reach bottom face"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
