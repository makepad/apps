
    use super::*;
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
    use crate::geom::attribute::AttributeStore;
    use crate::math::det;
    use crate::math::Point2;
    use crate::surface::plane::Plane;

    fn code(e: &SolidError) -> Option<i32> {
        e.upstream_status()
    }

    /// Runs `f` on a new B-rep (`new SmBrep()`) with an arena-only notification store.
    fn with_brep<R>(
        f: impl FnOnce(&mut Kernel, &mut Brep, &mut FaceBuildEnv<'_, '_>) -> R,
    ) -> (R, Brep) {
        let mut k = Kernel::default();
        let mut b = p3::new_brep(&mut k, tol::USE_DEFAULT, tol::USE_DEFAULT).unwrap();
        let mut records = crate::topology::topology::NotifyRecords::new();
        let mut attributes = AttributeStore::default();
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: None,
            key_of: &loopuse::notify_ref,
        };
        let mut marks = Marks::default();
        let this_face = |f: FaceId| loopuse::notify_ref(EntityRef::Face(f));
        let mut fenv = FaceBuildEnv {
            env: &mut env,
            marks: &mut marks,
            this_face: &this_face,
        };
        let r = f(&mut k, &mut b, &mut fenv);
        (r, b)
    }

    fn plane() -> Surface {
        Surface::from(Plane::from_normal(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ))
    }

    fn unit_box() -> Extent2d {
        Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(1.0, 1.0))
    }

    fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(a[0], a[1], a[2]),
                Point3::new(b[0], b[1], b[2]),
                None,
            )
            .unwrap(),
        )
    }

    #[test]
    fn horn_faces_keep_the_internal_pole_on_the_boundary() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::NurbCircleParam;
        use crate::surface::procedural_sweep::ProceduralSweep;

        with_brep(|k, b, fenv| {
            k.fixes.keep_exact_pcurves = true;
            let circle = |frame: Axis2Placement, start, end| {
                BSplineCurve::create_circle_segment(
                    3,
                    &frame,
                    2.0,
                    start,
                    end,
                    NurbCircleParam::Quadratic,
                )
                .unwrap()
            };
            let profile = circle(
                Axis2Placement::new(Vec3::ZERO, Vec3::Y, Vec3::Z),
                -270.0,
                90.0,
            );
            let path = circle(Axis2Placement::IDENTITY, -90.0, 0.0);
            let (definition, net) =
                ProceduralSweep::create_path_exact(&profile, &path, Vec3::Z).unwrap();
            let domain = net.natural_uv_domain();
            let mut surface = Surface::from(net);
            surface.set_sweep_definition(definition);
            let faces =
                create_faces_from_surface(k, b, Some(surface), &domain, ContinuityType::G1, fenv)
                    .unwrap();
            assert_eq!(faces.len(), 2);
            let mut area = 0.0;
            for face in faces {
                let wall = face2::surface(b, face).unwrap().unwrap();
                assert!(wall
                    .assert_valid(k, None, 0, crate::geom::assert_array::ObjectKey(0))
                    .unwrap());
                area += crate::mass::integrator::properties::face_area(k, b, face, 1e-6).unwrap();
            }
            let expected = 4.0 * det::powi(std::f64::consts::PI, 2);
            eprintln!("horn quarter area {area}, expected {expected}");
            assert!((area - expected).abs() < 1e-3, "{area}");
        });
    }

    #[test]
    fn null_surfaces_and_curves_are_null_pointer_statuses() {
        let (r, _) = with_brep(|k, b, fenv| {
            create_face_in_region_from_surface(k, b, None, None, &unit_box(), fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoSurfaceGiven));
        let (r, _) = with_brep(|k, b, fenv| {
            create_faces_from_surface(k, b, None, &unit_box(), ContinuityType::C0, fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoSurfaceGiven));
        let (r, _) = with_brep(|k, b, fenv| {
            create_faces_with_curves(k, b, None, &[4], None, &[], Some(plane()), fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR_NULL_POINTER));
        assert_eq!(e.topology_failure(), Some(&TopologyFailure::NoCurveGiven));
    }

    #[test]
    fn domain_outside_the_natural_one_is_sm_err_and_editing_is_untouched() {
        // a bilinear patch over [0, 1]^2; [-0.5, 1] x [0, 1] is not contained
        let bs = crate::nurbs::b_spline_surface::BSplineSurface::create_bilinear_surface(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(1.0, 1.0, 0.0),
        )
        .unwrap();
        let dom = Extent2d::from_points(Point2::new(-0.5, 0.0), Point2::new(1.0, 1.0));
        let (r, b) = with_brep(|k, b, fenv| {
            create_face_in_region_from_surface(k, b, None, Some(Surface::from(bs)), &dom, fenv)
        });
        let e = r.unwrap_err();
        assert_eq!(code(&e), Some(SM_ERR));
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::UvDomainOutsideSurface)
        );
        assert!(!b.editing_enabled());
    }

    #[test]
    fn open_or_empty_curve_sets_make_no_plane() {
        let open = vec![
            line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            line([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
        ];
        for curves in [open, Vec::new()] {
            let (r, _) = with_brep(|k, b, fenv| {
                create_planar_face_with_3d_curves(k, b, None, &curves, 1e-6, fenv)
            });
            let e = r.unwrap_err();
            assert_eq!(code(&e), Some(SM_ERR));
            // the plane's failure is kept as the cause, and gives the class
            let cause = e.cause().expect("the plane's failure is the cause");
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::NoPlaneThroughCurves {
                    class: cause.kind()
                })
            );
            assert_eq!(e.kind(), cause.kind());
            let (r, _) = with_brep(|k, b, fenv| {
                create_planar_faces_with_3d_curves(k, b, None, &curves, 1e-6, fenv)
            });
            let e = r.unwrap_err();
            assert_eq!(code(&e), Some(SM_ERR));
            let cause = e.cause().expect("the plane's failure is the cause");
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::NoPlaneThroughCurves {
                    class: cause.kind()
                })
            );
            assert_eq!(e.kind(), cause.kind());
        }
    }

    /// A failure that chains a caught error takes its class from it and keeps `SM_ERR`
    /// (`docs/failure-codes-and-reproduction.md` rule 6; review of #21110): an
    /// unsupported or invalid-input error caught by the plane or the face construction is
    /// reported as unsupported or invalid input, not as `failed`.
    #[test]
    fn a_caught_error_gives_the_plane_and_face_failures_their_class() {
        let unsupported = SolidError::topology("caught", TopologyFailure::NoEdgeToAimAt);
        assert_eq!(unsupported.kind(), ErrorKind::Unsupported);
        let e = plane_failed(unsupported.clone());
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::NoPlaneThroughCurves {
                class: ErrorKind::Unsupported
            })
        );
        assert_eq!(e.kind(), ErrorKind::Unsupported);
        assert_eq!(code(&e), Some(SM_ERR));
        assert_eq!(e.cause(), Some(&unsupported));

        let invalid = SolidError::topology("caught", TopologyFailure::NotASheet);
        for caught in [unsupported, invalid] {
            let e = caused(|class| TopologyFailure::FaceNotMade { class })(caught.clone());
            assert_eq!(
                e.topology_failure(),
                Some(&TopologyFailure::FaceNotMade {
                    class: caught.kind()
                })
            );
            assert_eq!(e.kind(), caught.kind(), "{caught:?}");
            assert_eq!(code(&e), Some(SM_ERR));
            assert_eq!(e.cause(), Some(&caught));
        }
    }

    /// #31814: a biquadratic patch with a `C0` crease at 0.5 in both U and V is split in both
    /// directions: a face for each piece a loop group covers, each on a piece with no crease
    /// left, and the B-rep passes the check. Split in U alone, each face kept its V crease
    /// (`Bad Surf Discontinuity`, and `Bad CurveKink` on the edges crossing it). The loops are
    /// the goldens' `topology.brep_p8` `make_faces_uv_crease_uv_*` ones: the full square and an
    /// inner one across both creases (4 faces, 2 before), and a strip left of the U crease
    /// across the V one (2 faces, 1 before). (A hole across a crease is not split in either
    /// direction: the crease segment would join two loops, and the split only parts one.)
    #[test]
    fn a_surface_creased_in_u_and_v_is_split_in_both() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        // degree 2, 4 spans, the middle knot doubled: a crease at 0.5
        let knots = vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0];
        let n = knots.len() - 3;
        let net: Vec<Vec<CPoint>> = (0..n)
            .map(|i| {
                (0..n)
                    .map(|j| {
                        let h = 0.1 * ((i * 7 + j * 3) % 5) as f64 - 0.2;
                        CPoint::new(i as f64 / (n - 1) as f64, j as f64 / (n - 1) as f64, h, NOW)
                    })
                    .collect()
            })
            .collect();
        let surface = || {
            let nl = NlSurface::new(net.clone(), 2, 2, knots.clone(), knots.clone()).unwrap();
            Surface::from(BSplineSurface::from_nurb(nl, false))
        };
        // A UV rectangle's four sides, counterclockwise; reversed, clockwise.
        let rect = |u0: f64, v0: f64, u1: f64, v1: f64, reversed: bool| {
            let corners = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
            let sides: Vec<Curve> = (0..4)
                .map(|i| {
                    let (a, b) = (corners[i], corners[(i + 1) % 4]);
                    Curve::from(Line::from_points(
                        Point3::new(a[0], a[1], 0.0),
                        Point3::new(b[0], b[1], 0.0),
                        2,
                    ))
                })
                .collect();
            if reversed {
                sides.into_iter().rev().collect()
            } else {
                sides
            }
        };
        let cases = [
            ("full", vec![rect(0.0, 0.0, 1.0, 1.0, false)], 4),
            ("inner", vec![rect(0.1, 0.2, 0.9, 0.8, false)], 4),
            ("left", vec![rect(0.1, 0.1, 0.4, 0.9, false)], 2),
        ];
        for (name, loops, faces) in cases {
            let orientations = loops
                .iter()
                .enumerate()
                .flat_map(|(i, l)| {
                    vec![
                        if i == 0 {
                            OrientType::Same
                        } else {
                            OrientType::Opposite
                        };
                        l.len()
                    ]
                })
                .collect();
            let input = FaceCurvesInput {
                loops: loops.iter().map(Vec::len).collect(),
                curves_3d: None,
                uv_curves: Some(loops.into_iter().flatten().collect()),
                orientations,
                loop_points: Vec::new(),
            };
            let (made, mut b) = with_brep(|k, b, fenv| {
                make_faces_with_curves(
                    k,
                    b,
                    None,
                    input,
                    surface(),
                    &unit_box(),
                    OrientType::Same,
                    fenv,
                )
            });
            let made = made.unwrap();
            assert_eq!(
                made.faces.len(),
                faces,
                "{name}: a face per piece the loops cover"
            );
            let mut k = Kernel::default();
            for &f in &made.faces {
                let s = b.face(f).unwrap().surface.clone().unwrap();
                let (u, v) = s
                    .find_knots_by_max_continuity(&k, ContinuityType::C0, false)
                    .unwrap();
                assert!(
                    u.is_empty() && v.is_empty(),
                    "{name}: face {f:?} keeps a crease: u {u:?}, v {v:?}"
                );
            }
            let sound = crate::topology::brep::validation::soundness(&mut k, &mut b).unwrap();
            assert!(sound.check.is_valid(), "{name}: {:?}", sound.check);
        }
    }

    /// A biquadratic patch over the unit square with these knots.
    fn creased_surface(u_knots: &[f64], v_knots: &[f64]) -> Surface {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let (nu, nv) = (u_knots.len() - 3, v_knots.len() - 3);
        let net: Vec<Vec<CPoint>> = (0..nu)
            .map(|i| {
                (0..nv)
                    .map(|j| {
                        let h = 0.1 * ((i * 7 + j * 3) % 5) as f64 - 0.2;
                        let (u, v) = (i as f64 / (nu - 1) as f64, j as f64 / (nv - 1) as f64);
                        CPoint::new(u, v, h, NOW)
                    })
                    .collect()
            })
            .collect();
        let nl = NlSurface::new(net, 2, 2, u_knots.to_vec(), v_knots.to_vec()).unwrap();
        Surface::from(BSplineSurface::from_nurb(nl, false))
    }

    /// The four sides of the box from `lo` to `hi` in UV, counterclockwise.
    fn box_sides(lo: [f64; 2], hi: [f64; 2]) -> Vec<Curve> {
        let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        (0..4)
            .map(|i| {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                Curve::from(Line::from_points(
                    Point3::new(a[0], a[1], 0.0),
                    Point3::new(b[0], b[1], 0.0),
                    2,
                ))
            })
            .collect()
    }

    /// solidcraft#31818: a vertex loop point between a curved side and the chords that side is
    /// classified by. Two loops on one piece of a surface creased in U, the point in the second
    /// loop and on the first one's side of a chord, and a point as near its arc on the other
    /// side.
    ///
    /// The round loop is four quarter arcs about (0.25, 0.75), radius 0.1, beside a box: chords
    /// of 15 degrees or less leave the point outside, in neither loop, and the first loop's face
    /// took it. The bitten loop is a box with a half circle of radius 0.1 about (0.25, 0.3) taken
    /// out of its top side, the second loop the half disk of radius 0.0998 in the bite: the
    /// bite's chords cut across the half disk, whose point the first loop took.
    #[test]
    fn a_vertex_loop_point_beside_an_arc_goes_to_the_loop_it_lies_in() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let arc = |center: [f64; 2], radius: f64, from: f64, to: f64| {
            let mut c = Curve::from(
                Ellipse::new_circle(
                    &k,
                    Point3::new(center[0], center[1], 0.0),
                    Vec3::X,
                    Vec3::Y,
                    Extent1d::from_min_max(from, to),
                    radius,
                    &EllipseOptions::default(),
                )
                .unwrap(),
            );
            c.convert_to_2d(&k).unwrap();
            c
        };
        let side = |a: [f64; 2], b: [f64; 2]| {
            let at = |p: [f64; 2]| Point3::new(p[0], p[1], 0.0);
            Curve::from(Line::from_points(at(a), at(b), 2))
        };
        let round: Vec<Curve> = [0.0, 90.0, 180.0, 270.0]
            .map(|d| arc([0.25, 0.75], 0.1, d, d + 90.0))
            .into();
        // (the bite is run clockwise: its arcs reversed)
        let bite = [0.25, 0.3];
        let bitten = vec![
            side([0.1, 0.1], [0.4, 0.1]),
            side([0.4, 0.1], [0.4, 0.3]),
            side([0.4, 0.3], [0.35, 0.3]),
            arc(bite, 0.1, 270.0, 360.0),
            arc(bite, 0.1, 180.0, 270.0),
            side([0.15, 0.3], [0.1, 0.3]),
            side([0.1, 0.3], [0.1, 0.1]),
        ];
        let mut bitten_ways = vec![OrientType::Same; 7];
        bitten_ways[3] = OrientType::Opposite;
        bitten_ways[4] = OrientType::Opposite;
        let r = 0.0998;
        // (as many curves as the bitten loop: a piece's later faces are counted with its first
        // loops' counts, the upstream bug of the module docs)
        let half_disk = vec![
            arc(bite, r, 180.0, 225.0),
            arc(bite, r, 225.0, 270.0),
            arc(bite, r, 270.0, 315.0),
            arc(bite, r, 315.0, 360.0),
            side([0.25 + r, 0.3], [0.3, 0.3]),
            side([0.3, 0.3], [0.2, 0.3]),
            side([0.2, 0.3], [0.25 - r, 0.3]),
        ];
        let boxed = box_sides([0.1, 0.1], [0.4, 0.4]);
        let same = |n: usize| vec![OrientType::Same; n];
        // (the loops, their curves and ways, the arcs' centre, a corner of the second loop)
        let cases = [
            (
                "round",
                vec![4, 4],
                [boxed, round].concat(),
                same(8),
                [0.25, 0.75],
                [0.35, 0.75],
            ),
            (
                "bitten",
                vec![7, 7],
                [bitten, half_disk].concat(),
                [bitten_ways, same(7)].concat(),
                bite,
                [0.25 + r, 0.3],
            ),
        ];
        let plain = [0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0];
        let creased = [0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0];
        let mut wrong = Vec::new();
        for (name, loops, uv_curves, orientations, centre, corner) in cases {
            // directions from the centre in steps of 1/48 turn over the lower right quarter,
            // so on and between the chords' ends, the point 0.0003 inside the second loop
            for step in 1..12 {
                let turn = -f64::from(step) * std::f64::consts::FRAC_PI_2 / 12.0;
                let reach = if name == "round" { 0.1 } else { r } - 3e-4;
                let uv = Point2::new(
                    centre[0] + reach * det::cos(turn),
                    centre[1] + reach * det::sin(turn),
                );
                let s = creased_surface(&creased, &plain);
                let p = s.evaluate_point(&k, uv).unwrap();
                let corner = s
                    .evaluate_point(&k, Point2::new(corner[0], corner[1]))
                    .unwrap();
                let input = FaceCurvesInput {
                    loops: loops.clone(),
                    curves_3d: None,
                    uv_curves: Some(uv_curves.clone()),
                    orientations: orientations.clone(),
                    loop_points: vec![p],
                };
                let at = format!("{name}, step {step}");
                let (made, mut b) = with_brep(|k, b, fenv| {
                    make_faces_with_curves(
                        k,
                        b,
                        None,
                        input,
                        s,
                        &unit_box(),
                        OrientType::Same,
                        fenv,
                    )
                });
                let made = made.unwrap_or_else(|e| panic!("{at}: {e}"));
                assert_eq!(made.faces.len(), 2, "{at}");
                let has = |f: FaceId, q: Point3| {
                    crate::topology::face::p4::vertices(&b, f, None, false, None)
                        .unwrap()
                        .iter()
                        .any(|&w| (b.vertex(w).unwrap().point - q).length() <= 1e-9)
                };
                let holders: Vec<FaceId> =
                    made.faces.iter().copied().filter(|&f| has(f, p)).collect();
                assert_eq!(holders.len(), 1, "{at}: one face has the point");
                if !has(holders[0], corner) {
                    wrong.push(at);
                    continue;
                }
                let mut k = Kernel::default();
                let sound = crate::topology::brep::validation::soundness(&mut k, &mut b).unwrap();
                assert!(sound.check.is_valid(), "{at}: {:?}", sound.check);
            }
        }
        assert!(wrong.is_empty(), "on the other loop's face: {wrong:?}");
    }

    /// solidcraft#31818: a vertex loop's point goes to the face on the piece of the creased
    /// surface it lies on. Biquadratic patches over the unit square, creased (the middle knot
    /// doubled) at 0.5 in U, in V or in both, the full square as the loop and one point of the
    /// surface as a vertex loop. Upstream gave the point to the first face made, the piece
    /// below 0.5, so a point past the crease became a vertex of a face whose surface does not
    /// reach it, and the check's `Bad Vertex Gap` refused the B-rep (`crease_u` and `crease_uv`
    /// at uv (0.8, 0.5), `crease_v` at (0.5, 0.8)). Now every point is a vertex of the B-rep and it
    /// passes the check, wherever the point lies. A point off the surface is refused, the
    /// sentence naming it.
    ///
    /// Two loops on one piece, the second loop's face holding the point: with every point of a
    /// piece given to its first face, the point lay outside that face's loop, and on the
    /// surface creased both ways the first loop's own split refused it.
    #[test]
    fn a_vertex_loop_point_goes_to_the_piece_it_lies_on() {
        // degree 2, 4 spans: C1 throughout, or the middle knot doubled, a crease at 0.5
        let plain = vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0];
        let creased = vec![0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0];
        let input = |point: Point3, (lo, hi): (f64, f64)| FaceCurvesInput {
            loops: vec![4],
            curves_3d: None,
            uv_curves: Some(box_sides([lo, lo], [hi, hi])),
            orientations: vec![OrientType::Same; 4],
            loop_points: vec![point],
        };
        let make = |s: Surface, point: Point3, across: (f64, f64)| {
            with_brep(|k, b, fenv| {
                make_faces_with_curves(
                    k,
                    b,
                    None,
                    input(point, across),
                    s,
                    &unit_box(),
                    OrientType::Same,
                    fenv,
                )
            })
        };
        let surfaces = [
            ("crease_u", (&creased, &plain)),
            ("crease_v", (&plain, &creased)),
            ("crease_uv", (&creased, &creased)),
        ];
        for (name, (u_knots, v_knots)) in surfaces {
            for uv in [[0.2, 0.5], [0.8, 0.5], [0.5, 0.2], [0.5, 0.8]] {
                let k = Kernel::default();
                let s = creased_surface(u_knots, v_knots);
                let p = s.evaluate_point(&k, Point2::new(uv[0], uv[1])).unwrap();
                let (made, mut b) = make(s, p, (0.0, 1.0));
                let made = made.unwrap_or_else(|e| panic!("{name} at {uv:?}: {e}"));
                assert!(!made.faces.is_empty(), "{name} at {uv:?}: no face");
                let nearest = b
                    .vertices()
                    .ids()
                    .map(|v| {
                        let q = b.vertex(v).unwrap().point;
                        det::hypot(det::hypot(q.x - p.x, q.y - p.y), q.z - p.z)
                    })
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    nearest <= 1e-12,
                    "{name} at {uv:?}: the point's vertex is {nearest} off"
                );
                let mut k = Kernel::default();
                let sound = crate::topology::brep::validation::soundness(&mut k, &mut b).unwrap();
                assert!(
                    sound.check.is_valid(),
                    "{name} at {uv:?}: {:?}",
                    sound.check
                );
            }
        }

        // a point 1 above the surface's point at uv (0.8, 0.5): on no piece
        let k = Kernel::default();
        let s = creased_surface(&creased, &plain);
        let on = s.evaluate_point(&k, Point2::new(0.8, 0.5)).unwrap();
        let p = Point3::new(on.x, on.y, on.z + 1.0);
        let (made, _) = make(s, p, (0.0, 1.0));
        let e = made.unwrap_err();
        assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");
        let text = e.to_string();
        assert!(
            text.contains("lies on no piece of the creased surface that bounds a face"),
            "{text}"
        );
        assert!(
            text.contains(&format!("({}, {}, {})", p.x, p.y, p.z)),
            "{text}"
        );

        // the loop on one quarter of the surface creased both ways, the point on the quarter
        // beside it across the V crease, which no loop is on: refused, not a face left out
        let s = creased_surface(&creased, &creased);
        let p = s.evaluate_point(&k, Point2::new(0.2, 0.8)).unwrap();
        let (made, _) = make(s, p, (0.1, 0.4));
        let e = made.unwrap_err();
        assert_eq!(e.kind(), ErrorKind::InvalidInput, "{e}");

        // two loops on the piece below the U crease, one each side of v = 0.5, the point in
        // either: its face is the one whose corners it lies between
        for (name, (u_knots, v_knots)) in surfaces {
            for v in [0.25, 0.75] {
                let s = creased_surface(u_knots, v_knots);
                let p = s.evaluate_point(&k, Point2::new(0.25, v)).unwrap();
                let corner = s.evaluate_point(&k, Point2::new(0.1, v - 0.15)).unwrap();
                let two = FaceCurvesInput {
                    loops: vec![4, 4],
                    curves_3d: None,
                    uv_curves: Some(
                        [
                            box_sides([0.1, 0.1], [0.4, 0.4]),
                            box_sides([0.1, 0.6], [0.4, 0.9]),
                        ]
                        .concat(),
                    ),
                    orientations: vec![OrientType::Same; 8],
                    loop_points: vec![p],
                };
                let (made, mut b) = with_brep(|k, b, fenv| {
                    make_faces_with_curves(k, b, None, two, s, &unit_box(), OrientType::Same, fenv)
                });
                let made = made.unwrap_or_else(|e| panic!("{name} at v {v}: {e}"));
                assert_eq!(made.faces.len(), 2, "{name} at v {v}");
                let has = |f: FaceId, at: Point3| {
                    crate::topology::face::p4::vertices(&b, f, None, false, None)
                        .unwrap()
                        .iter()
                        .any(|&w| (b.vertex(w).unwrap().point - at).length() <= 1e-12)
                };
                let holders: Vec<FaceId> =
                    made.faces.iter().copied().filter(|&f| has(f, p)).collect();
                assert_eq!(holders.len(), 1, "{name} at v {v}: one face has the point");
                assert!(
                    has(holders[0], corner),
                    "{name} at v {v}: the point is on the other loop's face"
                );
                let mut k = Kernel::default();
                let sound = crate::topology::brep::validation::soundness(&mut k, &mut b).unwrap();
                assert!(sound.check.is_valid(), "{name} at v {v}: {:?}", sound.check);
            }
        }
    }

    #[test]
    fn a_square_reaches_the_face_construction_and_restores_editing() {
        let square = vec![
            line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            line([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
            line([1.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            line([0.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
        ];
        // the wire edges are made; the face itself stops in MakeFaceTopology
        let (r, b) = with_brep(|k, b, fenv| {
            create_planar_face_with_3d_curves(k, b, None, &square, 1e-6, fenv)
        });
        match r {
            Ok(face) => assert!(face.is_some()),
            Err(e) => assert!(e.is_unported(), "{e}"),
        }
        assert!(!b.editing_enabled());
        let (r, b) = with_brep(|k, b, fenv| {
            create_face_in_region_from_surface(k, b, None, Some(plane()), &unit_box(), fenv)
        });
        match r {
            Ok(m) => assert_eq!(b.face(m.face).unwrap().rectangular_trim, 1),
            Err(e) => assert!(e.is_unported(), "{e}"),
        }
        assert!(!b.editing_enabled());
    }

    /// The faces `make_faces_with_curves` makes on a roof `z = 0.4 min(u, 1 - u)` over the
    /// unit square, creased along u = 0.5, from the outline [0.05, 0.95]^2 with `holes`
    /// ([u0, v0, u1, v1] each) cut from it: their areas and the check's failures.
    fn roof_faces_with_holes(holes: &[[f64; 4]]) -> (Vec<f64>, Vec<String>) {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;

        let net = (0..3)
            .map(|i| {
                (0..2)
                    .map(|j| {
                        let z = if i == 1 { 0.2 } else { 0.0 };
                        CPoint::new(0.5 * f64::from(i), f64::from(j), z, 1.0)
                    })
                    .collect()
            })
            .collect();
        let nl = NlSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let roof = Surface::from(BSplineSurface::from_nurb(nl, false));
        let uv_line = |a: [f64; 2], b: [f64; 2]| {
            Curve::from(Line::from_points(
                Point3::new(a[0], a[1], 0.0),
                Point3::new(b[0], b[1], 0.0),
                2,
            ))
        };
        let rect = |[u0, v0, u1, v1]: [f64; 4]| {
            vec![
                uv_line([u0, v0], [u1, v0]),
                uv_line([u1, v0], [u1, v1]),
                uv_line([u1, v1], [u0, v1]),
                uv_line([u0, v1], [u0, v0]),
            ]
        };
        let mut uv_curves = rect([0.05, 0.05, 0.95, 0.95]);
        let mut orientations = vec![OrientType::Same; 4];
        for &hole in holes {
            // a hole: the square's curves in reverse order, each run against
            uv_curves.extend(rect(hole).into_iter().rev());
            orientations.extend([OrientType::Opposite; 4]);
        }
        let input = FaceCurvesInput {
            loops: vec![4; 1 + holes.len()],
            curves_3d: None,
            uv_curves: Some(uv_curves),
            orientations,
            loop_points: Vec::new(),
        };
        let (made, _) = with_brep(|k, b, fenv| {
            let made = make_faces_with_curves(
                k,
                b,
                None,
                input,
                roof,
                &unit_box(),
                OrientType::Same,
                fenv,
            )
            .unwrap();
            let areas: Vec<f64> = made
                .faces
                .iter()
                .map(|&f| crate::mass::integrator::properties::face_area(k, b, f, 1e-10).unwrap())
                .collect();
            let check = crate::topology::brep::validation::soundness(k, b)
                .unwrap()
                .check;
            let failures: Vec<String> = check.failures().map(|f| f.name.to_string()).collect();
            (areas, failures)
        });
        made
    }

    /// (solidcraft#29698) A hole across a surface's crease: the crease splits the face in
    /// two, and each half has half the hole in its outline. The splitter read the hole's
    /// curves, which its loop runs against, from the wrong end, and upstream refused the
    /// iso segment from the outline to the hole, so no face was made. Each half is
    /// `(0.45 * 0.9 - 0.2 * 0.4) * sqrt(1 + 0.4^2)`.
    #[test]
    fn a_hole_across_a_crease_leaves_half_of_it_in_each_face() {
        let (areas, failures) = roof_faces_with_holes(&[[0.3, 0.3, 0.7, 0.7]]);
        assert_eq!(areas.len(), 2, "{areas:?}");
        assert!(failures.is_empty(), "{failures:?}");
        let half = (0.45 * 0.9 - 0.2 * 0.4) * 1.16_f64.sqrt();
        for area in areas {
            assert!((area - half).abs() < 1e-9 * half, "{area} against {half}");
        }
    }

    /// Two holes across the crease, one above the other: along the crease the first
    /// segment joins the outline to the lower hole, the second joins that loop to the upper
    /// hole, and the third splits the joined loop in two. Each half is
    /// `(0.45 * 0.9 - 0.2 * 0.2 - 0.2 * 0.25) * sqrt(1 + 0.4^2)`.
    #[test]
    fn two_holes_across_a_crease_leave_half_of_each_in_each_face() {
        let (areas, failures) =
            roof_faces_with_holes(&[[0.3, 0.15, 0.7, 0.35], [0.3, 0.6, 0.7, 0.85]]);
        assert_eq!(areas.len(), 2, "{areas:?}");
        assert!(failures.is_empty(), "{failures:?}");
        let half = (0.45 * 0.9 - 0.2 * 0.2 - 0.2 * 0.25) * 1.16_f64.sqrt();
        for area in areas {
            assert!((area - half).abs() < 1e-9 * half, "{area} against {half}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
