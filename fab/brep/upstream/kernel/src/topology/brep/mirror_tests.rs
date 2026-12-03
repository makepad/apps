
    use super::*;
    use crate::math::det;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::brep::p1;

    fn concave_arc_round(k: &mut Kernel) -> Brep {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::blend::fillet_solver::p1::FilletSurfaceGeneratorType;
        use crate::curve::composite_curve::OffsetCornerType;
        use crate::curve::curve::Curve;
        use crate::curve::ellipse::Ellipse;
        use crate::curve::line::Line;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::extent1d::Extent1d;
        use crate::math::{Point3, Vec3};
        use crate::query::api_queries::edge_closest_point;
        use crate::sweep::api_brep::TaperExtrude;
        use crate::sweep::extrude::{extrude, Draft, ExtrudeTolerances};
        let p = [
            Point3::new(-20., 0., 0.),
            Point3::new(20., 0., 0.),
            Point3::new(20., 0., -10.),
            Point3::new(-20., 0., -10.),
        ];
        let line = |a, b| Curve::from(Line::create_line_segment(3, a, b, None).unwrap());
        let angle = det::atan2(100.0_f64, 20.).to_degrees();
        let arc = Ellipse::create_canonical_circle(
            k,
            &Axis2Placement::new(Point3::new(0., 0., -110.), Vec3::X, Vec3::Z),
            10_400.0_f64.sqrt(),
            Some(&Extent1d::from_min_max(angle, 180. - angle)),
            None,
        )
        .unwrap();
        let curves = [
            line(p[0], p[1]),
            line(p[1], p[2]),
            Curve::from(arc),
            line(p[3], p[0]),
        ];
        let TaperExtrude::Solid(mut body) = extrude(
            k,
            &curves,
            Vec3::Y,
            10.,
            Some(Draft {
                angle_deg: 12.,
                corner: OffsetCornerType::CurveExtension,
            }),
            true,
            &ExtrudeTolerances {
                loop_gap: 1e-6,
                parallel: 1e-9,
            },
        )
        .unwrap() else {
            panic!("draft refused")
        };
        let at = Point3::new(
            0.0,
            10.0,
            -110.0 + 10_400.0_f64.sqrt() + 10.0 * det::tan(12.0_f64.to_radians()),
        );
        let edge = *body
            .edge_list()
            .iter()
            .find(|&&edge| {
                edge_closest_point(k, &body, edge, at).is_ok_and(|r| r.closest.distance < 0.01)
            })
            .unwrap();
        let mut session = FilletSession::new(k, &mut body).unwrap();
        session
            .prepare_per_edge_constant_radius(
                k,
                &[edge],
                &[0.2],
                &[FilletSurfaceGeneratorType::Circular],
                1,
                1.,
            )
            .unwrap();
        session.do_fillet(k).unwrap();
        drop(session);
        crate::topology::brep::p5::stitch_and_orient(
            k,
            &mut body,
            &crate::topology::brep::p5::StitchAndOrientOptions::default(),
        )
        .unwrap();
        body.refresh_cached_topology();
        body
    }

    /// A round on a drafted concave circular wall keeps its revolution parameterization
    /// when copied and reflected. The profile, draft and radius are independently chosen.
    #[test]
    fn mirrored_revolution_patches_keep_their_parameterization() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        use crate::math::Point3;
        use crate::topology::brep::mirror::mirror;
        use crate::topology::brep::valid_and_outward_failure;

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let mut body = concave_arc_round(&mut k);
        // Reload the exact round as modelling operations do before copying the body.
        let mut rounds = 0;
        let mut parameter_error = 0.0_f64;
        for face in body.face_list().to_vec() {
            let source = body.face(face).unwrap().surface.as_ref().unwrap();
            if matches!(
                source.procedural_blend(),
                Some(crate::surface::procedural_blend::BlendRef::Exact { .. })
            ) {
                rounds += 1;
                let record =
                    crate::surface::procedural_blend::convert::exact_to_record(&k, source).unwrap();
                assert_eq!(
                    record.net.kind,
                    crate::surface::procedural_blend::record::ExactNetKindRecord::Revolution
                );
                let mut restored =
                    crate::surface::procedural_blend::convert::exact_from_record(&k, &record)
                        .unwrap();
                let domain = body.face(face).unwrap().uv_domain;
                for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    for v in [0.0, 0.5, 1.0] {
                        let uv = domain.evaluate(u, v);
                        let expected = source.evaluate_point(&k, uv).unwrap();
                        let step_uv = restored.convert_uv_from_nurbs_to_step(&k, uv).unwrap();
                        let actual = restored.evaluate_step_point(&k, step_uv).unwrap();
                        let error = (actual - expected).length();
                        parameter_error = parameter_error.max(error);
                        assert!(error < 1e-9);
                    }
                }
                restored.set_owner(source.owner());
                restored.set_owner_zone_tol_3d(Some(body.face(face).unwrap().tolerance));
                body.face_mut(face).unwrap().surface = Some(restored);
            }
        }
        assert_eq!(rounds, 1);
        assert_eq!(valid_and_outward_failure(&mut k, &mut body).unwrap(), None);
        let checked =
            crate::topology::brep::validation::check_brep(&mut k, &mut body, CheckLevel::Level2)
                .unwrap();
        assert!(checked.is_valid(), "{:?}", checked.lines());
        let attributes = AttributeStore::default();
        let attrs = PropertyAttributes {
            store: &attributes,
            key_of: &|_| ObjectKey(0),
        };
        let before_volume = brep_volume(&k, &mut body, 1e-6, &attrs).unwrap();
        assert!(before_volume > 0.0);
        let vertices = p1::vertices(&body, None).unwrap();
        let before: Vec<Point3> = vertices
            .iter()
            .map(|&v| body.vertex(v).unwrap().point)
            .collect();
        let plane = Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Z);
        mirror(&mut k, &mut body, &plane).unwrap();
        assert_eq!(valid_and_outward_failure(&mut k, &mut body).unwrap(), None);
        let checked =
            crate::topology::brep::validation::check_brep(&mut k, &mut body, CheckLevel::Level2)
                .unwrap();
        assert!(checked.is_valid(), "{:?}", checked.lines());
        let after_volume = brep_volume(&k, &mut body, 1e-6, &attrs).unwrap();
        assert!((after_volume - before_volume).abs() < 1e-6 * before_volume);
        let mut vertex_error = 0.0_f64;
        for (&vertex, point) in vertices.iter().zip(before) {
            let expected = Point3::new(point.x, -point.y, point.z);
            let error = (body.vertex(vertex).unwrap().point - expected).length();
            vertex_error = vertex_error.max(error);
            assert!(error < 1e-10);
        }
        eprintln!("source volume={before_volume:.12}, mirrored volume={after_volume:.12}, parameter error={parameter_error:e}, vertex error={vertex_error:e}");
    }

    /// A shallow cylinder's support must reload before measuring its top round (#16297).
    #[test]
    fn shallow_arc_top_round_reloads_as_a_closed_solid_with_analytic_volume() {
        use crate::blend::fillet_executive::session::FilletSession;
        use crate::blend::fillet_solver::p1::FilletSurfaceGeneratorType;
        use crate::curve::curve::Curve;
        use crate::curve::ellipse::Ellipse;
        use crate::curve::line::Line;
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        use crate::math::Point3;
        use crate::query::api_queries::edge_closest_point;
        use crate::surface::procedural_blend::convert::{exact_from_record, exact_to_record};
        use crate::sweep::api_brep::TaperExtrude;
        use crate::sweep::extrude::{extrude, ExtrudeTolerances};
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        // Original geometry, constructed here without loading a reporter's design:
        // a 30 x 10 mm profile with a 0.5 mm crown, extruded 10 mm along Z.
        // R = (15^2 + 0.5^2) / (2 * 0.5) = 225.25 mm; centre (15, -214.75).
        let p = [
            Point3::new(0., 0., 0.),
            Point3::new(30., 0., 0.),
            Point3::new(30., 10., 0.),
            Point3::new(0., 10., 0.),
        ];
        let line = |a, b| Curve::from(Line::create_line_segment(3, a, b, None).unwrap());
        let arc =
            Ellipse::circle_from_3_points(&k, p[2], Point3::new(15., 10.5, 0.), p[3], 3, false)
                .unwrap();
        let curves = [
            line(p[0], p[1]),
            line(p[1], p[2]),
            Curve::from(arc),
            line(p[3], p[0]),
        ];
        let TaperExtrude::Solid(mut body) = extrude(
            &mut k,
            &curves,
            Vec3::Z,
            10.,
            None,
            true,
            &ExtrudeTolerances {
                loop_gap: 1e-6,
                parallel: 1e-9,
            },
        )
        .unwrap() else {
            panic!("shallow arc extrusion refused")
        };
        let at = Point3::new(15., 10.5, 10.);
        let edge = *body
            .edge_list()
            .iter()
            .find(|&&edge| {
                edge_closest_point(&k, &body, edge, at).is_ok_and(|r| r.closest.distance < 1e-6)
            })
            .unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_per_edge_constant_radius(
                &mut k,
                &[edge],
                &[2.],
                &[FilletSurfaceGeneratorType::Circular],
                1,
                1.,
            )
            .unwrap();
        session.do_fillet(&mut k).unwrap();
        drop(session);
        crate::topology::brep::p5::stitch_and_orient(
            &mut k,
            &mut body,
            &crate::topology::brep::p5::StitchAndOrientOptions::default(),
        )
        .unwrap();
        body.refresh_cached_topology();

        let mut rounds = 0;
        for face in body.face_list().to_vec() {
            let source = body.face(face).unwrap().surface.as_ref().unwrap();
            if matches!(
                source.procedural_blend(),
                Some(crate::surface::procedural_blend::BlendRef::Exact { .. })
            ) {
                rounds += 1;
                let record = exact_to_record(&k, source).unwrap();
                // This derives and builds the cylinder support. Before the endpoint-tangent
                // fix, the shallow arc's recovered centre/radius failed `evaluates_as`.
                let mut restored = exact_from_record(&k, &record).unwrap();
                restored.set_owner(source.owner());
                restored.set_owner_zone_tol_3d(Some(body.face(face).unwrap().tolerance));
                body.face_mut(face).unwrap().surface = Some(restored);
            }
        }
        assert_eq!(rounds, 1);
        assert!(crate::topology::brep::is_manifold_solid(&body).unwrap());
        assert_eq!(
            crate::topology::brep::valid_and_outward_failure(&mut k, &mut body).unwrap(),
            None
        );
        let checked = check_brep(&mut k, &mut body, CheckLevel::Level2).unwrap();
        assert!(checked.is_valid(), "{:?}", checked.lines());

        // Independently integrate horizontal sections, keeping the end planes x=0,30.
        // A(rho) = 30*(-214.75) + 15*sqrt(rho^2-225) + rho^2*asin(15/rho).
        // Below z=8: rho=R. On the 2 mm round: rho=R-2+sqrt(4-(z-8)^2).
        // V = 8*A(R) + integral_0^(pi/2) A(R-2+2*cos(t))*2*cos(t) dt.
        // Composite Simpson integration at 512 and 1024 intervals agrees within 3e-10
        // mm^3, giving 3074.25085063447 mm^3 (unrounded: 3100.02221869620 mm^3).
        let attributes = AttributeStore::default();
        let attrs = PropertyAttributes {
            store: &attributes,
            key_of: &|_| ObjectKey(0),
        };
        let volume = brep_volume(&k, &mut body, 1e-6, &attrs).unwrap();
        let expected = 3074.25085063447;
        // Absolute 0.0001 mm^3 tolerance, about 3.3e-8 relative.
        assert!((volume - expected).abs() < 1e-4, "volume={volume:.12}");
    }

    #[test]
    fn mirrors_a_box_in_a_plane_through_its_side() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(1.0, 2.0, 3.0), 2.0, 3.0, 4.0).unwrap();
        let vertices = p1::vertices(&b, None).unwrap();
        let before: Vec<Vec3> = vertices
            .iter()
            .map(|&v| b.vertex(v).unwrap().point)
            .collect();
        // the plane x = 2 (normal +X)
        let plane = Axis2Placement::new(Vec3::new(2.0, 0.0, 0.0), Vec3::Y, Vec3::Z);
        mirror(&mut k, &mut b, &plane).unwrap();
        for (&v, p) in vertices.iter().zip(&before) {
            let q = b.vertex(v).unwrap().point;
            assert!((q.x - (4.0 - p.x)).abs() < 1e-12 && q.y == p.y && q.z == p.z);
        }
        // every edge curve follows its vertices
        for e in p1::edges(&b, None).unwrap() {
            let edge = b.edge(e).unwrap();
            let curve = edge.curve.as_ref().unwrap();
            let start = curve.evaluate_point(&k, edge.interval.min()).unwrap();
            let end = curve.evaluate_point(&k, edge.interval.max()).unwrap();
            let on_vertex = |p: Vec3| {
                p1::vertices(&b, None)
                    .unwrap()
                    .iter()
                    .any(|&v| (b.vertex(v).unwrap().point - p).length() < 1e-9)
            };
            assert!(on_vertex(start) && on_vertex(end));
        }
        // a second mirror restores the box
        mirror(&mut k, &mut b, &plane).unwrap();
        for (&v, p) in vertices.iter().zip(&before) {
            assert!((b.vertex(v).unwrap().point - *p).length() < 1e-12);
        }
    }

    /// A reflection keeps each face's UV domain, as a rotation does. A box (x 6 to 8, y ±0.25,
    /// z 2 to 4.5) less a whole torus (radii 7 and 1 about z, its centre circle at z = 4)
    /// leaves the torus a face over a sliver of its surface; mirrored in y = 0
    /// (`SmBrep::Transform` of diag(1, −1, 1)), its surface is the torus's NURB with its
    /// control points reflected, in the same parameters, so the face's rectangle is the same
    /// one. `SetSurface` gave it the new surface's whole natural domain.
    #[test]
    fn a_reflection_keeps_each_faces_uv_domain() {
        use crate::boolean::api_brep::boolean_difference;
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::primitive::api_primitives::create_torus;
        use crate::topology::face::p1::calculate_uv_domain_from_uv_trim_curves;

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let block = create_box(&mut k, Vec3::new(6.0, -0.25, 2.0), 2.0, 0.5, 2.5).unwrap();
        let torus = create_torus(&mut k, Vec3::new(0.0, 0.0, 4.0), 7.0, 1.0).unwrap();
        let mut b = boolean_difference(&mut k, block, torus).unwrap();
        let faces = p1::faces(&b, None).unwrap();
        let before: Vec<_> = faces
            .iter()
            .map(|&f| b.face(f).unwrap().uv_domain)
            .collect();
        // the groove's face covers a sliver of its surface
        let narrow = faces.iter().zip(&before).any(|(&f, d)| {
            let s = b.face(f).unwrap().surface.as_ref().unwrap();
            let n = s.natural_uv_domain_with_nurb(&k).unwrap();
            d.size().x < 0.1 * n.size().x
        });
        assert!(narrow, "no face narrower than its surface: {before:?}");
        let volume = brep_volume_default(&k, &mut b, 1e-8).unwrap();

        let matrix = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        transform_matrix(&mut k, &mut b, &matrix, true).unwrap();
        assert!(level2_valid(&mut k, &mut b));
        let mirrored = brep_volume_default(&k, &mut b, 1e-8).unwrap();
        assert!(
            (mirrored - volume).abs() <= 1e-9 * volume,
            "{mirrored} {volume}"
        );
        for (&f, d) in faces.iter().zip(&before) {
            assert_eq!(b.face(f).unwrap().uv_domain, *d, "face {f:?}");
            // and the rectangle holds the face's UV trims, made again on the new surface
            let trims = calculate_uv_domain_from_uv_trim_curves(&k, &mut b, f, true, false, false)
                .unwrap()
                .domain;
            let tol = 1e-9 * d.size().length();
            assert!(
                d.contains_point(trims.min(), tol) && d.contains_point(trims.max(), tol),
                "face {f:?}: trims {trims:?} outside {d:?}"
            );
        }
    }

    /// A cylinder of radius 10 and height 100 at x = 50, mirrored in the plane x = 0: its two
    /// end circles stay circles of radius 10 (not the rational B-splines of their NURBs,
    /// WR-21139), and each edge parameter gives the mirror of the point it gave before, so
    /// the edge intervals stay valid. A second mirror gives the source points back.
    #[test]
    fn mirrors_a_cylinder_s_circles_as_circles() {
        use crate::curve::curve::p2::CurveKind;
        use crate::primitive::api_primitives::create_cylinder;
        let mut k = Kernel::default();
        let mut b = create_cylinder(&mut k, Vec3::new(50.0, 0.0, 0.0), 10.0, 100.0).unwrap();
        let samples = |k: &Kernel, b: &Brep| -> Vec<Vec<Vec3>> {
            p1::edges(b, None)
                .unwrap()
                .iter()
                .map(|&e| {
                    let edge = b.edge(e).unwrap();
                    let (lo, hi) = (edge.interval.min(), edge.interval.max());
                    let curve = edge.curve.as_ref().unwrap();
                    [0.0, 0.2, 0.5, 0.7, 1.0]
                        .iter()
                        .map(|f| curve.evaluate_point(k, lo + f * (hi - lo)).unwrap())
                        .collect()
                })
                .collect()
        };
        let circles = |b: &Brep| -> usize {
            p1::edges(b, None)
                .unwrap()
                .iter()
                .filter(
                    |&&e| match b.edge(e).unwrap().curve.as_ref().unwrap().kind() {
                        CurveKind::Line(_) => false,
                        CurveKind::Ellipse(c) => {
                            assert!(c.is_circle_class() && (c.radius() - 10.0).abs() < 1e-12);
                            true
                        }
                        other => panic!("a curved edge is not a circle: {other:?}"),
                    },
                )
                .count()
        };
        assert_eq!(circles(&b), 2);
        let before = samples(&k, &b);
        // the plane x = 0 (normal +X)
        let plane = Axis2Placement::new(Vec3::ZERO, Vec3::Y, Vec3::Z);
        mirror(&mut k, &mut b, &plane).unwrap();
        assert_eq!(circles(&b), 2);
        for (got, want) in samples(&k, &b).iter().zip(&before) {
            for (q, p) in got.iter().zip(want) {
                let expected = Vec3::new(-p.x, p.y, p.z);
                assert!(
                    (*q - expected).length() < 1e-9,
                    "{q:?}, expected {expected:?}"
                );
            }
        }
        mirror(&mut k, &mut b, &plane).unwrap();
        assert_eq!(circles(&b), 2);
        for (got, want) in samples(&k, &b).iter().zip(&before) {
            for (q, p) in got.iter().zip(want) {
                assert!((*q - *p).length() < 1e-9, "{q:?}, expected {p:?}");
            }
        }
    }

    fn points(b: &Brep) -> Vec<Vec3> {
        p1::vertices(b, None)
            .unwrap()
            .iter()
            .map(|&v| b.vertex(v).unwrap().point)
            .collect()
    }

    fn counts(b: &Brep) -> [usize; 3] {
        [
            p1::faces(b, None).unwrap().len(),
            p1::edges(b, None).unwrap().len(),
            p1::vertices(b, None).unwrap().len(),
        ]
    }

    fn level2_valid(k: &mut Kernel, b: &mut Brep) -> bool {
        crate::topology::brep::validation::standing(k, b)
            .unwrap()
            .check
            .is_valid()
    }

    /// The rotation rows of the goldens' singular matrices (`mat0046`): rows 0 and 1
    /// perpendicular unit vectors, row 2 zero, so `AngleBetween` fails.
    fn rank_two(t: [f64; 3]) -> [[f64; 4]; 4] {
        let (a, c) = (0.3_f64, 0.8_f64);
        let (ca, sa, cc, sc) = (det::cos(a), det::sin(a), det::cos(c), det::sin(c));
        [
            [ca, sa, 0.0, 0.0],
            [-sa * cc, ca * cc, sc, 0.0],
            [0.0, 0.0, 0.0, 0.0],
            [t[0], t[1], t[2], 1.0],
        ]
    }

    #[test]
    fn a_singular_matrix_refuses_a_solid_and_leaves_it_untouched() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::new(1.0, 2.0, 3.0), 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        let r = transform_matrix(&mut k, &mut b, &rank_two([1.0, -2.0, 0.5]), true);
        assert!(zero_length(&r), "{r:?}");
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [6, 12, 8]);
        assert!(level2_valid(&mut k, &mut b));
    }

    #[test]
    fn a_tiny_uniform_scale_refuses_a_solid_it_would_shrink_below_its_tolerances() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        let s = 5e-7;
        let m = [
            [s, 0.0, 0.0, 0.0],
            [0.0, s, 0.0, 0.0],
            [0.0, 0.0, s, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let r = transform_matrix(&mut k, &mut b, &m, true);
        assert!(zero_length(&r), "{r:?}");
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [6, 12, 8]);
    }

    /// A matrix the decomposition cannot take (a NaN entry) fails as
    /// `MatrixNotDecomposed`, keeps the decomposition's error as its cause and takes its
    /// class from it, with status `SM_ERR`; the box is left as it was (review of #21132).
    #[test]
    fn a_matrix_the_decomposition_refuses_keeps_its_error_as_the_cause() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        let m = [
            [f64::NAN, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let e = transform_matrix(&mut k, &mut b, &m, true).unwrap_err();
        let cause = e.cause().expect("the decomposition's error is the cause");
        assert_eq!(cause.operation(), "geom::matrix::Matrix::sv_decompose");
        assert_eq!(cause.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::MatrixNotDecomposed {
                class: crate::error::ErrorKind::InvalidInput
            })
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [6, 12, 8]);
    }

    fn zero_length(r: &Result<()>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { reason, .. }) if *reason == "zero-length vector")
    }

    #[test]
    fn a_degenerate_matrix_upstreams_branch_would_not_reproduce_is_refused() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 2.0, 3.0, 4.0).unwrap();
        let before = points(&b);
        // short rows 0 and 1 at 45 degrees: their dot (8.1e-13) passes the branch's
        // absolute test, their cross product fails AngleBetween, and the unit rows'
        // frame would apply a different (valid) map
        let a = 0.9e-6;
        let sheared = [
            [a, 0.0, 0.0, 0.0],
            [a, a, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // row 2 off the cross product of perpendicular short rows 0 and 1
        let off_axis = [
            [1e-7, 0.0, 0.0, 0.0],
            [0.0, 1e-7, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        // a non-finite translation
        let mut nan_t = rank_two([0.0; 3]);
        nan_t[3][0] = f64::NAN;
        for m in [sheared, off_axis, nan_t] {
            let r = transform_matrix(&mut k, &mut b, &m, true);
            assert!(zero_length(&r), "{m:?}: {r:?}");
            assert_eq!(points(&b), before);
            assert_eq!(counts(&b), [6, 12, 8]);
        }
    }

    #[test]
    fn a_singular_matrix_maps_a_planar_sheet_to_its_exact_image() {
        let mut k = Kernel::default();
        let mut b = crate::primitive::api_primitives::create_plane(
            &mut k,
            Vec3::new(0.5, -1.0, 0.0),
            3.0,
            2.0,
        )
        .unwrap();
        let before = points(&b);
        let t = [1.0, -2.0, 0.5];
        let m = rank_two(t);
        transform_matrix(&mut k, &mut b, &m, true).unwrap();
        assert_eq!(counts(&b), [1, 4, 4]);
        let image = |p: Vec3| {
            Vec3::new(
                p.x * m[0][0] + p.y * m[1][0] + p.z * m[2][0] + t[0],
                p.x * m[0][1] + p.y * m[1][1] + p.z * m[2][1] + t[1],
                p.x * m[0][2] + p.y * m[1][2] + p.z * m[2][2] + t[2],
            )
        };
        for (q, p) in points(&b).into_iter().zip(before) {
            assert!((q - image(p)).length() < 1e-12, "{q:?} {:?}", image(p));
        }
        assert!(level2_valid(&mut k, &mut b));
    }

    #[test]
    fn a_degenerate_matrix_with_a_zero_row_is_refused_before_any_copy() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_plane(&mut k, Vec3::ZERO, 3.0, 2.0).unwrap();
        let before = points(&b);
        let mut m = rank_two([0.0; 3]);
        m[1] = [0.0, 0.0, 0.0, 0.0];
        let r = transform_matrix(&mut k, &mut b, &m, true);
        assert!(zero_length(&r), "{r:?}");
        assert_eq!(points(&b), before);
        assert_eq!(counts(&b), [1, 4, 4]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
