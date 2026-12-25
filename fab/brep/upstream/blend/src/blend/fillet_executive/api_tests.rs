
    use super::*;
    use crate::error::SM_ERR_INVALID_INPUT;
    use crate::math::Vec3;
    use crate::topology::brep::p1;
    use crate::topology::brep::p2::is_manifold_solid;

    fn boxed(k: &mut Kernel) -> Brep {
        crate::primitive::api_primitives::create_box(k, Vec3::ZERO, 10.0, 20.0, 30.0).unwrap()
    }

    /// A chamfer and a round of a plate with two holes, made with each split's face domains
    /// kept for all its classifications and with each one worked out per point as before
    /// (#6478; the kernel's `memoize_curve_caches` off runs every such shortcut in full): the
    /// same body and volume bits, with fewer domains worked out
    /// ([`WorkCounters::face_trim_domains`](crate::kernel::WorkCounters::face_trim_domains)).
    /// The splits of the top face classify several rails and corners each, so a split that
    /// keeps its domains works out each face's once.
    #[test]
    fn keeping_a_splits_face_domains_gives_the_body_of_working_them_out_per_point() {
        let made = |off: bool, round: bool| {
            let mut k = Kernel {
                memoize_curve_caches: !off,
                ..Default::default()
            };
            let mut body =
                crate::primitive::api_primitives::create_box(&mut k, Vec3::ZERO, 60.0, 30.0, 5.0)
                    .unwrap();
            for x in [15.0, 45.0] {
                let drill = crate::primitive::api_primitives::create_cylinder(
                    &mut k,
                    Vec3::new(x, 15.0, -1.0),
                    5.0,
                    7.0,
                )
                .unwrap();
                body = crate::boolean::api_brep::boolean_difference(&mut k, body, drill).unwrap();
            }
            if round {
                circular_fillet(&mut k, &mut body, 1.0).unwrap();
            } else {
                chamfer_fillet(&mut k, &mut body, 1.0).unwrap();
            }
            let worked_out = k.work_counters.face_trim_domains();
            crate::topology::integrity::check(&body).unwrap();
            (shape(&body), volume(&k, &mut body).to_bits(), worked_out)
        };
        for round in [false, true] {
            let (shape_each, volume_each, each) = made(true, round);
            let (shape_kept, volume_kept, kept) = made(false, round);
            assert!(
                kept > 0 && kept < each,
                "round {round}: kept domains work out fewer ({kept} against {each})"
            );
            assert_eq!(shape_kept, shape_each, "round {round}: the same body");
            assert_eq!(volume_kept, volume_each, "round {round}: the same volume");
        }
    }

    /// The face count, every vertex's point and tolerance and every edge's tolerance, as bits.
    fn shape(b: &Brep) -> Vec<u64> {
        let mut bits = vec![u64::try_from(b.face_list().len()).unwrap()];
        for (_, v) in b.vertices().iter() {
            bits.extend([v.point.x, v.point.y, v.point.z, v.tolerance].map(f64::to_bits));
        }
        bits.extend(b.edges().iter().map(|(_, e)| e.tolerance.to_bits()));
        bits
    }

    /// A fillet that fails after it has edited the body leaves the body as it came in,
    /// whatever its error; a fillet that succeeds keeps its edit.
    #[test]
    fn a_fillet_fails_as_a_whole() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edge = p1::edges(&body, None).unwrap()[0];
        let vertex = body.vertices().ids().next().unwrap();
        let edit = |b: &mut Brep| -> Result<()> {
            b.vertex_mut(vertex)?.point.x += 1.0;
            b.edge_mut(edge)?.tolerance *= 2.0;
            Ok(())
        };
        let before = shape(&body);

        let failed = failing_as_a_whole(&mut k, &mut body, |_, b| {
            edit(b)?;
            Err(no_edges())
        });
        // #13790: the API's refusal of its arguments is a typed blend failure with the
        // status of the bare `Upstream` it replaced
        let failed = failed.unwrap_err();
        assert_eq!(failed.blend_failure(), Some(&BlendFailure::NoEdgesGiven));
        assert_eq!(failed.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(failed.sm_status(), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(failed.upstream_status(), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(failed.operation(), OP);
        assert_eq!(shape(&body), before);

        // a cancel that fires during the fillet ends it as `Cancelled`, the body put back
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        let cancelled = failing_as_a_whole(&mut k, &mut body, |_, b| {
            edit(b)?;
            token.cancel();
            Ok(())
        });
        assert!(matches!(cancelled, Err(SolidError::Cancelled { .. })));
        assert_eq!(shape(&body), before);
        k.clear_cancel_token();

        failing_as_a_whole(&mut k, &mut body, |_, b| edit(b)).unwrap();
        assert_ne!(shape(&body), before);
    }

    /// WR-212: a fillet of a closed and manifold body whose result is not
    /// (an edge left with two edge uses) fails with the executive's failure status, naming
    /// no entity, and the solid is put back; a cancel during the fillet stays `Cancelled`;
    /// a result that stays one is kept, and a body that was none to begin with is not
    /// checked.
    #[test]
    fn a_solid_is_kept_closed() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edge = p1::edges(&body, None).unwrap()[0];
        let open = |b: &mut Brep| -> Result<()> {
            b.edge_mut(edge)?.edgeuses.truncate(2);
            Ok(())
        };
        let widen = |b: &mut Brep| -> Result<()> {
            b.edge_mut(edge)?.tolerance *= 2.0;
            Ok(())
        };
        assert!(is_manifold_solid(&body).unwrap());
        let before = shape(&body);

        let refused = keeping_a_solid_closed(&mut k, &mut body, |_, b| {
            widen(b)?;
            open(b)
        })
        .unwrap_err();
        assert!(
            matches!(refused.blend_failure(), Some(BlendFailure::Defect { .. })),
            "{refused:?}"
        );
        assert!(refused.is_defect(), "{refused:?}");
        assert_eq!(refused.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(refused.operation(), OP);
        assert_eq!(refused.entity(), None);
        assert!(is_manifold_solid(&body).unwrap());
        assert_eq!(shape(&body), before);

        // a cancel that fires during the fillet wins over the check of its result
        let token = crate::kernel::CancelToken::new();
        k.set_cancel_token(token.clone());
        let cancelled = keeping_a_solid_closed(&mut k, &mut body, |_, b| {
            open(b)?;
            token.cancel();
            Ok(())
        });
        assert!(matches!(cancelled, Err(SolidError::Cancelled { .. })));
        assert_eq!(shape(&body), before);
        k.clear_cancel_token();

        keeping_a_solid_closed(&mut k, &mut body, |_, b| widen(b)).unwrap();
        assert!(is_manifold_solid(&body).unwrap());
        assert_ne!(shape(&body), before);

        open(&mut body).unwrap();
        assert!(!is_manifold_solid(&body).unwrap());
        let open_before = shape(&body);
        keeping_a_solid_closed(&mut k, &mut body, |_, b| widen(b)).unwrap();
        assert_ne!(shape(&body), open_before);
    }

    #[test]
    fn second_radius_offsets_the_second_surface_by_its_own_radius() {
        let offsets = |second: Option<f64>| {
            let mut k = Kernel::default();
            let mut body = boxed(&mut k);
            let mut session = FilletSession::new(&mut k, &mut body).unwrap();
            let edge = p1::edges(session.target(), None).unwrap()[0];
            let edgeuse = session.blend_edgeuse(&k, edge).unwrap().unwrap();
            let solver = match second {
                Some(r) => session
                    .new_constant_radius_solver_with_second(&k, edgeuse, 0.5, r, 1e-6, 0.5, 0.03)
                    .unwrap(),
                None => session
                    .new_constant_radius_solver(&k, edgeuse, 0.5, 1e-6, 0.5, 0.03)
                    .unwrap(),
            };
            session
                .solver(solver)
                .unwrap()
                .base()
                .offsets_data()
                .unwrap()
                .surfaces
                .map(|s| s.unwrap().surface.offset_distance().abs())
        };
        assert_eq!(offsets(None), [0.5, 0.5]);
        assert_eq!(offsets(Some(1.0)), [0.5, 1.0]);
    }

    #[test]
    fn per_edge_constant_distance_prepares_constant_distance_solvers() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edges = p1::edges(&body, None).unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_per_edge_constant_distance(
                &mut k,
                &edges[..2],
                &[0.5, 0.75],
                &[FilletSurfaceGeneratorType::Circular; 2],
                1,
                1.0,
            )
            .unwrap();
        for i in 0..2 {
            let solver = session.solver(FilletSolverId(i)).unwrap();
            assert!(matches!(
                solver,
                crate::blend::fillet_executive::session::SolverObject::ConstantDistance(_)
            ));
        }
    }

    #[test]
    fn all_edge_setup_loads_one_solver_per_edge_with_the_blending_handler() {
        for solver_kind in [
            AllEdgeSolver::ConstantRadius,
            AllEdgeSolver::ConstantDistance,
        ] {
            let mut k = Kernel::default();
            let mut body = boxed(&mut k);
            let mut session = FilletSession::new(&mut k, &mut body).unwrap();
            let generator = session
                .add_surface_generator(FilletSurfaceGenerator::Linear)
                .unwrap();
            session.set_self_intersection_handler(Some(MakeSurfaceBlendSih::new(1.0)));
            let edges = p1::edges(session.target(), None).unwrap();
            for (i, edge) in edges.iter().enumerate() {
                let edgeuse = session.blend_edgeuse(&k, *edge).unwrap().unwrap();
                let solver = match solver_kind {
                    AllEdgeSolver::ConstantRadius => session
                        .new_constant_radius_solver(&k, edgeuse, 0.5, 1e-6, 0.5, 0.03)
                        .unwrap(),
                    AllEdgeSolver::ConstantDistance => session
                        .new_constant_distance_solver(&k, edgeuse, 0.5, 1e-6, 0.5, 0.03)
                        .unwrap(),
                };
                assert_eq!(solver.0 as usize, i);
                session.set_solver_generator(solver, generator).unwrap();
                session.load_solver(&k, solver).unwrap();
                let base = session.solver(solver).unwrap().base();
                assert_eq!(
                    base.self_intersection_handler().unwrap(),
                    Some(crate::blend::fillet_intersector::HandlingAlgorithmType::Blending)
                );
            }
            // clearing the executive's handler is seen by every loaded solver
            session.set_self_intersection_handler(None);
            for i in 0..edges.len() {
                let id = FilletSolverId(u32::try_from(i).unwrap());
                let base = session.solver(id).unwrap().base();
                assert_eq!(base.self_intersection_handler().unwrap(), None);
            }
            session.create_corners(&k, None).unwrap();
            let corners = session.fillet_corners().unwrap();
            assert_eq!(corners.len(), 8);
            for corner in &corners {
                session.set_corner_bevel(*corner, true).unwrap();
                assert!(session.corner(*corner).unwrap().is_bevel_corner());
            }
        }
    }

    fn sized_box(k: &mut Kernel, length: f64, width: f64, height: f64) -> Brep {
        crate::primitive::api_primitives::create_box(k, Vec3::ZERO, length, width, height).unwrap()
    }

    #[test]
    fn bevel_corner_of_a_vertex_and_of_a_vertex_without_entry() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edges = p1::edges(&body, None).unwrap();
        let vertices = p1::vertices(&body, None).unwrap();
        let mut session = FilletSession::new(&mut k, &mut body).unwrap();
        session
            .prepare_constant_radius_edges(&mut k, &edges[..1], 0.5, 1, 1, 1.0)
            .unwrap();
        session.create_corners(&k, None).unwrap();
        let mut beveled = 0;
        for vertex in &vertices {
            match session.set_bevel_corner(*vertex) {
                Ok(()) => beveled += 1,
                Err(error) => assert_eq!(
                    error.upstream_status(),
                    Some(crate::error::SM_ERR_NULL_POINTER)
                ),
            }
        }
        // one edge: corners at its two end vertices only
        assert_eq!(beveled, 2);
        for corner in session.fillet_corners().unwrap() {
            assert!(session.corner(corner).unwrap().is_bevel_corner());
        }
    }

    #[test]
    fn bevel_corners_without_edges_is_invalid_input() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let r = set_bevel_corners(&mut k, &mut body, &[], 1.0, &[]);
        assert!(matches!(r, Err(ref e) if e.upstream_status() == Some(SM_ERR_INVALID_INPUT)));
        assert_eq!(p1::faces(&body, None).unwrap().len(), 6);
    }

    /// #19823: each of the API's checks of its arguments is its own named cause, of class
    /// `InvalidInput`, keeping the status `SM_ERR_INVALID_INPUT` it replaced and its numbers.
    #[test]
    fn each_argument_check_names_its_cause() {
        use crate::error::ErrorKind;
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edges = p1::edges(&body, None).unwrap();
        let tolerance = body.tolerance();
        let check = |r: Result<()>, cause: BlendFailure| {
            let e = r.unwrap_err();
            assert_eq!(e.blend_failure(), Some(&cause), "{e:?}");
            assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e:?}");
            assert_eq!(e.upstream_status(), Some(SM_ERR_INVALID_INPUT), "{e:?}");
            assert_eq!(e.operation(), OP, "{e:?}");
            assert!(!e.is_defect() && !e.is_refusal(), "{e:?}");
        };
        check(
            fillet_edges(&mut k, &mut body, &[], 1.0, 1, 1, 1.0),
            BlendFailure::NoEdgesGiven,
        );
        let tiny = tolerance;
        check(
            fillet_edges(&mut k, &mut body, &edges[..1], tiny, 1, 1, 1.0),
            BlendFailure::SizeBelowResolution {
                size: tiny,
                tolerance,
            },
        );
        check(
            fillet_edges_per_edge(
                &mut k,
                &mut body,
                &edges[..2],
                &[1.0],
                &[FilletSurfaceGeneratorType::Circular; 2],
                1,
                1.0,
            ),
            BlendFailure::PerEdgeListLength { edges: 2, given: 1 },
        );
        check(
            chamfer_fillet(&mut k, &mut body, tiny),
            BlendFailure::SizeBelowResolution {
                size: tiny,
                tolerance,
            },
        );
        assert_eq!(p1::faces(&body, None).unwrap().len(), 6);
    }

    #[test]
    fn single_box_edge_fillet_is_a_closed_manifold_solid() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edge = p1::edges(&body, None).unwrap()[0];
        fillet_edges(&mut k, &mut body, &[edge], 0.5, 1, 1, 1.0).unwrap();
        assert_eq!(p1::faces(&body, None).unwrap().len(), 7);
        for edge in p1::edges(&body, None).unwrap() {
            assert!(crate::topology::edge::is_manifold(&body, edge).unwrap());
        }
        assert!(!k.context.doing_boolean());
    }

    #[test]
    fn per_edge_fillet_matches_the_shared_parameter_fillet() {
        let mut k = Kernel::default();
        let mut shared = boxed(&mut k);
        let edge = p1::edges(&shared, None).unwrap()[0];
        fillet_edges(&mut k, &mut shared, &[edge], 0.5, 1, 1, 1.0).unwrap();
        let mut k = Kernel::default();
        let mut per_edge = boxed(&mut k);
        fillet_edges_per_edge(
            &mut k,
            &mut per_edge,
            &[edge],
            &[0.5],
            &[FilletSurfaceGeneratorType::Circular],
            1,
            1.0,
        )
        .unwrap();
        assert_eq!(
            p1::edges(&per_edge, None).unwrap().len(),
            p1::edges(&shared, None).unwrap().len()
        );
        assert_eq!(
            p1::vertices(&per_edge, None).unwrap().len(),
            p1::vertices(&shared, None).unwrap().len()
        );
    }

    #[test]
    fn empty_or_mismatched_lists_are_invalid_input_without_edits() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edges = p1::edges(&body, None).unwrap();
        let invalid = |r: Result<()>| matches!(r, Err(ref e) if e.upstream_status() == Some(SM_ERR_INVALID_INPUT));
        assert!(invalid(fillet_edges(
            &mut k,
            &mut body,
            &[],
            0.5,
            1,
            1,
            1.0
        )));
        assert!(invalid(fillet_edges_per_edge(
            &mut k,
            &mut body,
            &edges[..2],
            &[0.5],
            &[FilletSurfaceGeneratorType::Circular; 2],
            1,
            1.0,
        )));
        assert_eq!(p1::faces(&body, None).unwrap().len(), 6);
    }

    /// The reported line/arc prism: the cap round trims the radius 8 wall;
    /// it must not replace that wall by a tangent extension of its spline net.
    #[test]
    fn fillet_cap_end_keeps_neighbouring_arc_wall_cylindrical() {
        use crate::curve::curve::Curve;
        use crate::primitive::api_curves::{create_arc, create_line_segment};
        use crate::query::api_queries::edge_closest_point;
        use crate::surface::implicit::{off_surface_bound, Implicit};
        use crate::surface::surface::SurfaceKind;
        use crate::sweep::api_brep::create_taper_extrude;

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let y = -6.928203230275509;
        let points = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(30.0, 0.0, 0.0),
            Vec3::new(34.0, y, 0.0),
            Vec3::new(50.0, y, 0.0),
            Vec3::new(50.0, 20.0, 0.0),
            Vec3::new(0.0, 20.0, 0.0),
        ];
        let curves: Vec<Curve> = (0..6)
            .map(|i| {
                if i == 1 {
                    Curve::from(create_arc(Vec3::new(38.0, 0.0, 0.0), 8.0, 180.0, 240.0).unwrap())
                } else {
                    Curve::from(create_line_segment(points[i], points[(i + 1) % 6]).unwrap())
                }
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        let mut body = create_taper_extrude(&mut k, &refs, 12.0, 0.0, 3, false).unwrap();
        let edge = body
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                edge_closest_point(&k, &body, e, Vec3::new(15.0, 0.0, 12.0))
                    .unwrap()
                    .closest
                    .distance
                    < 1e-9
            })
            .unwrap();
        fillet_edges(&mut k, &mut body, &[edge], 1.0, 1, 1, 1.0).unwrap();
        let mut radii = Vec::new();
        let mut planes = 0;
        for face in p1::faces(&body, None).unwrap() {
            match body.face(face).unwrap().surface.as_ref().unwrap().kind() {
                SurfaceKind::Plane(_) => planes += 1,
                SurfaceKind::Cone(c) if c.is_cylinder() => {
                    radii.push(c.radius(0.0));
                    if (c.radius(0.0) - 8.0).abs() < 1e-9 {
                        let frame = c.rev().position();
                        assert!((frame.origin().x - 38.0).abs() < 1e-9);
                        assert!(frame.origin().y.abs() < 1e-9);
                        assert!((frame.z_axis().z.abs() - 1.0).abs() < 1e-9);
                    }
                }
                SurfaceKind::BSpline(net) => {
                    // A rational net need not carry an analytic label. Prove the
                    // whole surface, not sampled points, lies on one of the two
                    // cylinders derived from the profile and the round's supports. The wall's
                    // net is continued past its ends, which adds rounding (about 4e-12), so
                    // the proved distance is held to 1e-9, as the radii below are.
                    let wall = Implicit::Cone {
                        origin: Vec3::new(38.0, 0.0, 0.0),
                        axis: Vec3::new(0.0, 0.0, 1.0),
                        radius: 8.0,
                        tan_angle: 0.0,
                    };
                    let round = Implicit::Cone {
                        origin: Vec3::new(0.0, 1.0, 11.0),
                        axis: Vec3::new(1.0, 0.0, 0.0),
                        radius: 1.0,
                        tan_angle: 0.0,
                    };
                    let on = |form: &Implicit| {
                        off_surface_bound(net, form, net)
                            .unwrap()
                            .is_some_and(|off| off < 1e-9)
                    };
                    if on(&wall) {
                        radii.push(8.0);
                    } else {
                        assert!(on(&round), "unexpected fillet surface");
                        radii.push(1.0);
                    }
                }
                other => panic!("unexpected fillet face: {other:?}"),
            }
        }
        radii.sort_by(f64::total_cmp);
        assert_eq!(planes, 7);
        assert_eq!(radii.len(), 2);
        assert!((radii[0] - 1.0).abs() < 1e-9);
        assert!((radii[1] - 8.0).abs() < 1e-9);
        crate::topology::integrity::check(&body).unwrap();
        assert!(is_manifold_solid(&body).unwrap());
        // The volume in closed form: the profile's area (its polygon, by the shoelace
        // formula, plus the radius 8 arc's 60 degree segment, which bulges outwards)
        // times the height 12, less the round. The round takes the corner
        // 0 < y < 1, 11 < z < 12 outside the unit circle about (y, z) = (1, 11), whose
        // area is 1 - pi/4, from x = 0 to the radius 8 wall continued as the same
        // cylinder, x = 38 - sqrt(64 - y^2): 30 (1 - pi/4) up to x = 30, plus the sliver
        // between x = 30 and that wall, integrated below over y (midpoint rule).
        let h = 48.0_f64.sqrt();
        // Vertices (0, 0), (30, 0), (34, -h), (50, -h), (50, 20), (0, 20): the shoelace
        // sum is -30 h + 16 h + 50 (20 + h) + 1000 = 2000 + 36 h.
        let polygon = 1000.0 + 18.0 * h;
        let segment = 32.0 * (std::f64::consts::FRAC_PI_3 - 3.0_f64.sqrt() / 2.0);
        let n = 20_000_i32;
        let sliver: f64 = (0..n)
            .map(|i| {
                let y = (f64::from(i) + 0.5) / f64::from(n);
                let depth = 1.0 - (1.0 - (y - 1.0) * (y - 1.0)).sqrt();
                depth * (8.0 - (64.0 - y * y).sqrt()) / f64::from(n)
            })
            .sum();
        let expected =
            (polygon + segment) * 12.0 - 30.0 * (1.0 - std::f64::consts::FRAC_PI_4) - sliver;
        let after = volume(&k, &mut body);
        assert!(
            (after - expected).abs() <= 1e-6 * expected,
            "{after} vs {expected}"
        );
    }

    fn volume(k: &Kernel, body: &mut Brep) -> f64 {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        let store = AttributeStore::default();
        let key_of = |_: EntityRef| ObjectKey(0);
        brep_volume(
            k,
            body,
            1e-9,
            &PropertyAttributes {
                store: &store,
                key_of: &key_of,
            },
        )
        .unwrap()
    }

    fn post_foot(k: &mut Kernel) -> (Brep, [EdgeId; 2]) {
        use crate::boolean::api_brep::{boolean_difference, boolean_union};
        use crate::primitive::api_primitives::create_box;
        use crate::topology::{edge, vertex};

        let plate = create_box(k, Vec3::ZERO, 50.0, 50.0, 4.0).unwrap();
        let post = create_box(k, Vec3::new(0.0, 0.0, 4.0), 10.0, 10.0, 30.0).unwrap();
        let cut = create_box(k, Vec3::new(10.0, 10.0, -1.0), 5.0, 5.0, 6.0).unwrap();
        let joined = boolean_union(k, plate, post).unwrap();
        let body = boolean_difference(k, joined, cut).unwrap();
        let edges = [Vec3::new(10.0, 5.0, 4.0), Vec3::new(5.0, 10.0, 4.0)].map(|at| {
            body.edge_list()
                .iter()
                .copied()
                .find(|&e| {
                    let (Some(a), Some(z)) = edge::start_end_vertices(&body, e).unwrap() else {
                        return false;
                    };
                    let a = vertex::point(&body, a).unwrap();
                    let z = vertex::point(&body, z).unwrap();
                    let midpoint = a + (z - a) * 0.5;
                    (midpoint - at).length() < 1e-9
                })
                .unwrap()
        });
        (body, edges)
    }

    #[test]
    fn joint_post_foot_blends_at_the_limit_in_the_kernel_api() {
        for (section, code, area) in [
            (FilletSurfaceGeneratorType::Linear, 0, 0.5),
            (FilletSurfaceGeneratorType::Circular, 1, 1.0 - PI / 4.0),
        ] {
            for per_edge in [false, true] {
                let mut k = Kernel {
                    fixes: crate::kernel::UpstreamFixes::all(),
                    ..Kernel::default()
                };
                let (mut body, edges) = post_foot(&mut k);
                let blend = |k: &mut Kernel, b: &mut Brep, picks: &[EdgeId], size| {
                    if per_edge {
                        fillet_edges_per_edge(k, b, picks, &[size; 2], &[section; 2], 1, 1.0)
                    } else {
                        fillet_edges(k, b, picks, size, code, 1, 1.0)
                    }
                };
                let limit = 5.0_f64;
                let before = shape(&body);
                let got = blend(&mut k, &mut body, &edges, limit.next_up());
                assert!(
                    matches!(got, Err(SolidError::FilletRefused { fit, .. }) if fit.size == limit),
                    "{section:?}, per_edge={per_edge}: {got:?}",
                );
                assert_eq!(shape(&body), before);

                for size in [limit.next_down(), limit] {
                    let (mut attempt, picks) = post_foot(&mut k);
                    blend(&mut k, &mut attempt, &picks, size).unwrap();
                    assert!(is_manifold_solid(&attempt).unwrap());
                    crate::topology::integrity::check(&attempt).unwrap();
                    let want = 12_900.0 + 20.0 * size * size * area;
                    let got = volume(&k, &mut attempt);
                    assert!((got - want).abs() <= 1e-9 * want, "{got} vs {want}");
                }
            }
        }
    }

    #[test]
    fn joint_post_foot_blends_through_a_direct_session() {
        use crate::blend::blend_corner::TurnChoice;
        use crate::geom::attribute::{ids, Attribute, Behavior};

        let mut failed = Vec::new();
        for (code, area, turn) in [
            (0, 0.5, TurnChoice::Mitre),
            (1, 1.0 - PI / 4.0, TurnChoice::Mitre),
            (0, 0.5, TurnChoice::Auto),
            (1, 1.0 - PI / 4.0, TurnChoice::Auto),
        ] {
            let mut k = Kernel {
                fixes: crate::kernel::UpstreamFixes::all(),
                ..Kernel::default()
            };
            let (mut body, edges) = post_foot(&mut k);
            let mark = ids::USER_1;
            let bottom = body
                .face_list()
                .iter()
                .copied()
                .find(|&face| {
                    let surface = crate::topology::face::p2::surface(&body, face)
                        .unwrap()
                        .unwrap();
                    let crate::surface::surface::SurfaceKind::Plane(plane) = surface.kind() else {
                        return false;
                    };
                    let (origin, normal, _) = plane.is_planar();
                    origin.z == 0.0 && normal.z.abs() == 1.0
                })
                .unwrap();
            body.add_attribute(
                EntityRef::Face(bottom),
                Attribute::new(mark, Behavior::Copy),
            )
            .unwrap();
            let result = {
                let mut session = FilletSession::new(&mut k, &mut body).unwrap();
                session.set_turns(turn);
                session
                    .prepare_constant_radius_edges(&mut k, &edges, 5.0, code, 1, 1.0)
                    .unwrap();
                session.do_fillet(&mut k)
            };
            if let Err(error) = result {
                failed.push((code, turn, error));
                continue;
            }
            stitch_and_orient(&mut k, &mut body, &StitchAndOrientOptions::default()).unwrap();
            body.refresh_cached_topology();
            assert!(is_manifold_solid(&body).unwrap());
            crate::topology::integrity::check(&body).unwrap();
            let retained: usize = body
                .face_list()
                .iter()
                .map(|&face| {
                    body.entity_attributes(EntityRef::Face(face))
                        .into_iter()
                        .filter(|(_, a)| a.attribute_id() == mark)
                        .count()
                })
                .sum();
            assert_eq!(
                retained, 1,
                "the application attribute survives the session hand-back"
            );
            let want = 12_900.0 + 500.0 * area;
            let got = volume(&k, &mut body);
            assert!((got - want).abs() <= 1e-9 * want, "{got} vs {want}");
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn post_foot_log_rolls_back_when_cancelled_after_both_groups_finish() {
        use crate::blend::definition_check::BlendFaceLog;
        use crate::kernel::CancelToken;

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let (mut body, edges) = post_foot(&mut k);
        let shape_before = shape(&body);
        let log_before = BlendFaceLog {
            sessions: vec![Vec::new()],
        };
        k.blend_face_log = Some(log_before.clone());
        let stop = CancelToken::new();
        k.set_cancel_token(stop.clone());

        let result = keeping_a_solid_closed(&mut k, &mut body, |k, body| {
            {
                let mut session = FilletSession::new(k, body)?;
                session.prepare_constant_radius_edges(k, &edges, 5.0, 1, 1, 1.0)?;
                session.do_fillet(k)?;
            }
            assert_eq!(k.blend_face_log.as_ref().unwrap().sessions.len(), 3);
            assert_ne!(shape(body), shape_before);
            stop.cancel();
            Ok(())
        });
        assert!(
            matches!(result, Err(SolidError::Cancelled { .. })),
            "{result:?}"
        );
        assert_eq!(shape(&body), shape_before);
        assert_eq!(k.blend_face_log, Some(log_before));
    }

    #[test]
    fn a_shorter_lifted_rail_trim_does_not_certify_the_nominal_size() {
        use crate::blend::blend_corner::separate_ends::{plan, SectionKind, SeparateEndPlan};
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::math::Point3;
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::surface::surface::{Surface, SurfaceKind};
        use crate::topology::edgeuse::p1 as eu1;
        use crate::topology::face::p2 as face2;
        use crate::topology::{edge, vertex};

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let (mut b, edges) = post_foot(&mut k);
        let corner = Vec3::new(10.0, 10.0, 4.0);
        let end = Vec3::new(15.0, 10.0, 4.0);
        let rail = b
            .edge_list()
            .iter()
            .copied()
            .find(|&edge_id| {
                let (Some(a), Some(z)) = edge::start_end_vertices(&b, edge_id).unwrap() else {
                    return false;
                };
                let [a, z] = [a, z].map(|v| vertex::point(&b, v).unwrap());
                (a == corner && z == end) || (z == corner && a == end)
            })
            .unwrap();
        let (Some(a), Some(z)) = edge::start_end_vertices(&b, rail).unwrap() else {
            panic!("two rail vertices");
        };
        let points = [a, z].map(|v| vertex::point(&b, v).unwrap());
        let delta = edge::tolerance(&b, rail)
            .unwrap()
            .min(vertex::tolerance(&b, a).unwrap())
            .min(vertex::tolerance(&b, z).unwrap())
            / 4.0;
        assert!(delta > 0.0 && end.x - delta < end.x);
        let eu = edge::edgeuses(&b, rail, None, None)
            .unwrap()
            .into_iter()
            .find(|&eu| {
                eu1::face(&b, eu).unwrap().is_some_and(|face| {
                    matches!(face2::surface(&b, face).unwrap().map(Surface::kind),
                    Some(SurfaceKind::Plane(plane)) if plane.position().z_axis().z.abs() == 1.0)
                })
            })
            .unwrap();
        let face = eu1::face(&b, eu).unwrap().unwrap();
        let Some(SurfaceKind::Plane(plane)) = face2::surface(&b, face).unwrap().map(Surface::kind)
        else {
            panic!("planar floor");
        };
        let interval = edge::interval(&b, rail).unwrap();
        let trims = [end.x - delta, end.x.next_down()].map(|end_x| {
            let [a, z] = points.map(|point| {
                let moved = if point == end {
                    Vec3::new(end_x, point.y, point.z)
                } else {
                    point
                };
                let uv = plane.project_point_to_uv_domain(moved);
                Point3::new(uv.x, uv.y, 0.0)
            });
            let span = z - a;
            let direction = span / span.length();
            let scale = span.length() / interval.length();
            Curve::from(Line::from_parts(
                BSplineCurve::new(2),
                a - interval.min() * scale * direction,
                direction,
                interval,
                scale,
                false,
            ))
        });
        let owner = eu1::uv_trim_curve(&b, eu).unwrap().1.unwrap();
        for kind in [SectionKind::Chamfer, SectionKind::Round] {
            assert!(matches!(
                plan(&k, &mut b, &edges, &[5.0], kind).unwrap(),
                SeparateEndPlan::Ends(_)
            ));
        }
        for trim in trims {
            b.edgeuse_mut(owner).unwrap().uv_trim_curve = Some(trim);
            for kind in [SectionKind::Chamfer, SectionKind::Round] {
                assert!(!matches!(
                    plan(&k, &mut b, &edges, &[5.0], kind).unwrap(),
                    SeparateEndPlan::Ends(_)
                ));
                assert!(!matches!(
                    plan(&k, &mut b, &edges, &[6.0], kind).unwrap(),
                    SeparateEndPlan::Limited { size: 5.0, .. }
                ));
            }
        }
    }

    #[test]
    fn missing_uv_can_be_proved_without_committing_it_and_displaced_uv_cannot() {
        use crate::blend::blend_corner::separate_ends::{plan, SectionKind, SeparateEndPlan};
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::math::Point3;
        use crate::surface::surface::{Surface, SurfaceKind};
        use crate::topology::edgeuse::p1 as edgeuse;
        use crate::topology::face::{p2 as face, p4 as face_uses};
        use crate::topology::{edge, vertex};

        let mut k = Kernel {
            fixes: crate::kernel::UpstreamFixes::all(),
            ..Kernel::default()
        };
        let (mut body, edges) = post_foot(&mut k);
        assert!(matches!(
            plan(&k, &mut body, &edges, &[6.0], SectionKind::Chamfer).unwrap(),
            SeparateEndPlan::Limited { size: 5.0, .. },
        ));
        let b = &mut body;
        let [edge_id, _] = edges;
        let displacement = Vec3::new(1e-6, 0.0, 0.0);
        let (Some(start), Some(end)) = edge::start_end_vertices(b, edge_id).unwrap() else {
            panic!("the selected line has two vertices");
        };
        let vertices = [start, end];
        let points = vertices.map(|v| vertex::point(b, v).unwrap());
        assert!(vertices
            .into_iter()
            .all(|v| vertex::tolerance(b, v).unwrap() > displacement.x));

        let floor = edge::faces(b, edge_id, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                matches!(
                    face::surface(b, f).unwrap().map(Surface::kind),
                    Some(SurfaceKind::Plane(p))
                        if p.position().origin().z == 4.0 && p.position().z_axis().z.abs() == 1.0
                )
            })
            .expect("the floor beside the selected foot edge");
        let occurrence = face_uses::upward_edgeuses(b, floor, false, None)
            .unwrap()
            .into_iter()
            .find(|&eu| edgeuse::edge(b, eu).unwrap() == Some(edge_id))
            .expect("the selected edge on the floor");
        let (Some(_), Some(owner)) = edgeuse::uv_trim_curve(b, occurrence).unwrap() else {
            panic!("the selected occurrence has a pcurve");
        };
        // Uncached trims are generated by the usual planar drop on the proof
        // copy. The 6 mm refusal must not populate the caller's missing curve.
        b.edgeuse_mut(owner).unwrap().uv_trim_curve = None;
        assert!(edgeuse::uv_trim_curve(b, occurrence).unwrap().0.is_none());
        let before = shape(b);
        let zones = [
            edge::tolerance(b, edge_id).unwrap(),
            vertex::tolerance(b, start).unwrap(),
            vertex::tolerance(b, end).unwrap(),
        ];
        assert!(matches!(
            plan(&k, b, &edges, &[6.0], SectionKind::Chamfer).unwrap(),
            SeparateEndPlan::Limited { size: 5.0, .. },
        ));
        assert!(edgeuse::uv_trim_curve(b, occurrence).unwrap().0.is_none());
        assert_eq!(shape(b), before);
        assert_eq!(
            zones,
            [
                edge::tolerance(b, edge_id).unwrap(),
                vertex::tolerance(b, start).unwrap(),
                vertex::tolerance(b, end).unwrap()
            ]
        );

        let Some(SurfaceKind::Plane(plane)) = face::surface(b, floor).unwrap().map(Surface::kind)
        else {
            panic!("the floor's plane");
        };
        let [a, z] = points.map(|p| plane.project_point_to_uv_domain(p + displacement));
        let shifted = Line::from_points(Point3::new(a.x, a.y, 0.0), Point3::new(z.x, z.y, 0.0), 2);
        // Keep the existing topology, vertices, 3D edge and tolerances.
        b.edgeuse_mut(owner).unwrap().uv_trim_curve = Some(Curve::from(shifted));
        for size in [4.2, 5.0, 6.0] {
            assert!(matches!(
                plan(&k, b, &edges, &[size], SectionKind::Chamfer).unwrap(),
                SeparateEndPlan::NotApplicable,
            ));
        }
    }

    #[test]
    fn issue_1421_all_edge_fillet_leaves_the_cached_topology_current() {
        const RADIUS: f64 = 3.0;
        let mut k = Kernel::default();
        let mut body = sized_box(&mut k, 600.0, 400.0, 18.0);
        let edges = p1::edges(&body, None).unwrap();
        fillet_edges(&mut k, &mut body, &edges, RADIUS, 1, 1, 1.0).unwrap();
        // Immediately, with no caller refresh: the port's cached face, loop and shell
        // fields have to agree with the use links the fillet rewired.
        crate::topology::integrity::check(&body).unwrap();
        assert_eq!(p1::faces(&body, None).unwrap().len(), 26);
        assert_eq!(p1::edges(&body, None).unwrap().len(), 48);
        assert_eq!(p1::vertices(&body, None).unwrap().len(), 24);
        assert!(is_manifold_solid(&body).unwrap());
        // The rounded box is its inner box grown by the radius ball: the inner box, six
        // face slabs, twelve quarter cylinders and eight sphere octants.
        let [a, b, c] = [
            600.0 - 2.0 * RADIUS,
            400.0 - 2.0 * RADIUS,
            18.0 - 2.0 * RADIUS,
        ];
        let want = a * b * c
            + 2.0 * (a * b + b * c + c * a) * RADIUS
            + PI * (a + b + c) * RADIUS * RADIUS
            + 4.0 / 3.0 * PI * RADIUS * RADIUS * RADIUS;
        let got = volume(&k, &mut body);
        assert!((got - want).abs() <= 1e-9 * want, "{got} vs {want}");
    }

    #[test]
    fn every_fillet_entry_point_leaves_the_cached_topology_current() {
        fn check_entry(name: &str, fillet: impl FnOnce(&mut Kernel, &mut Brep)) {
            let mut k = Kernel::default();
            let mut body = boxed(&mut k);
            fillet(&mut k, &mut body);
            if let Err(error) = crate::topology::integrity::check(&body) {
                panic!("{name}: {error:?}");
            }
        }
        check_entry("fillet_edges", |k, body| {
            let edges = p1::edges(body, None).unwrap();
            fillet_edges(k, body, &edges[..1], 0.5, 1, 1, 1.0).unwrap();
        });
        check_entry("fillet_edges_per_edge", |k, body| {
            let edges = p1::edges(body, None).unwrap();
            fillet_edges_per_edge(
                k,
                body,
                &edges[..1],
                &[0.5],
                &[FilletSurfaceGeneratorType::Circular],
                1,
                1.0,
            )
            .unwrap();
        });
        check_entry("variable_radius_fillet", |k, body| {
            let edges = p1::edges(body, None).unwrap();
            variable_radius_fillet(k, body, &edges[..1], 0.5, 2.0, 1, 1).unwrap();
        });
        check_entry("circular_fillet", |k, body| {
            circular_fillet(k, body, 0.5).unwrap();
        });
        check_entry("chamfer_fillet", |k, body| {
            chamfer_fillet(k, body, 0.5).unwrap();
        });
        check_entry("set_bevel_corners", |k, body| {
            let edges = p1::edges(body, None).unwrap();
            let vertices = p1::vertices(body, None).unwrap();
            set_bevel_corners(k, body, &edges, 0.5, &vertices).unwrap();
        });
    }

    fn bilinear_surface(corners: &[[f64; 3]; 4]) -> Surface {
        Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
                Vec3::from(corners[0]),
                Vec3::from(corners[1]),
                Vec3::from(corners[2]),
                Vec3::from(corners[3]),
            )
            .unwrap(),
        )
    }

    fn sheet(k: &mut Kernel, surfaces: &[&Surface]) -> (Brep, Vec<FaceId>) {
        let mut body = crate::topology::brep::p3::new_brep(
            k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        let mut faces = Vec::new();
        for surface in surfaces {
            faces.push(create_face_from_surface(k, &mut body, surface).unwrap());
        }
        (body, faces)
    }

    const FIRST_SURFACE: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [0.0, 10.0, 0.0],
        [10.0, 10.0, 0.0],
    ];
    const SECOND_SURFACE: [[f64; 3]; 4] = [
        [5.0, 0.0, -5.0],
        [5.0, 0.0, 5.0],
        [5.0, 10.0, -5.0],
        [5.0, 10.0, 5.0],
    ];
    const ADJACENT_SURFACE: [[f64; 3]; 4] = [
        [10.0, 0.0, 0.0],
        [10.0, 0.0, 10.0],
        [10.0, 10.0, 0.0],
        [10.0, 10.0, 10.0],
    ];

    #[test]
    fn surface_surface_fillet_leaves_the_caller_and_result_cached_topology_current() {
        let mut k = Kernel::default();
        let first = bilinear_surface(&FIRST_SURFACE);
        let second = bilinear_surface(&SECOND_SURFACE);
        let (mut body, faces) = sheet(&mut k, &[&first, &second]);
        let fillet = surface_surface_fillet(
            &mut k,
            FilletSurfaceArg::Face {
                body: &mut body,
                face: faces[0],
            },
            FilletSurfaceArg::FirstBodyFace(faces[1]),
            2.0,
            2.0,
            0.01,
            0,
            false,
            false,
        )
        .unwrap()
        .unwrap();
        // Both the borrowed body the rails merged into and the returned B-rep.
        crate::topology::integrity::check(&fillet).unwrap();
        crate::topology::integrity::check(&body).unwrap();
        assert_eq!(p1::faces(&body, None).unwrap().len(), 4);

        // Free surfaces have only the returned B-rep to finalize.
        let mut k = Kernel::default();
        let first = bilinear_surface(&FIRST_SURFACE);
        let second = bilinear_surface(&SECOND_SURFACE);
        let fillet = surface_surface_fillet(
            &mut k,
            FilletSurfaceArg::Free(&first),
            FilletSurfaceArg::Free(&second),
            2.0,
            2.0,
            0.01,
            0,
            false,
            false,
        )
        .unwrap()
        .unwrap();
        crate::topology::integrity::check(&fillet).unwrap();
    }

    #[test]
    fn surface_surface_fillet_error_propagates_and_finalizes_the_caller_topology() {
        let mut k = Kernel::default();
        let first = bilinear_surface(&FIRST_SURFACE);
        let second = bilinear_surface(&ADJACENT_SURFACE);
        let (mut body, faces) = sheet(&mut k, &[&first, &second]);
        let before = shape(&body);
        let result = surface_surface_fillet(
            &mut k,
            FilletSurfaceArg::Face {
                body: &mut body,
                face: faces[0],
            },
            FilletSurfaceArg::FirstBodyFace(faces[1]),
            0.001,
            0.001,
            0.01,
            2,
            false,
            false,
        );
        // The executive's own error, not a finalization error.
        assert!(matches!(
            result,
            Err(ref e) if e.upstream_status() == Some(crate::error::SM_ERR)
        ));
        crate::topology::integrity::check(&body).unwrap();
        assert_eq!(p1::faces(&body, None).unwrap().len(), 2);
        assert_eq!(shape(&body), before);
    }

    #[test]
    fn a_failed_variable_radius_fillet_keeps_its_error_and_a_current_body() {
        let mut k = Kernel::default();
        let mut body = boxed(&mut k);
        let edge = p1::edges(&body, None).unwrap()[0];
        let result = variable_radius_fillet(&mut k, &mut body, &[edge], 0.5, 30.0, 1, 1);
        assert!(matches!(
            result,
            Err(ref e) if e.upstream_status() == Some(crate::error::SM_ERR)
        ));
        crate::topology::integrity::check(&body).unwrap();
        assert_eq!(p1::faces(&body, None).unwrap().len(), 6);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
