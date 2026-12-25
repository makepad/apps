
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::error::curve::{BaseCurveMethod, CurveFailure};
    use crate::error::topology::TopologyFailure;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::geom_utility::p2::ContinuityType;
    use crate::math::det;
    use crate::nurbs::b_spline_curve::p1::BSplineCurveForm;
    use crate::primitive::api_curves;

    #[test]
    fn issue_33727_crossing_profile_is_refused() {
        let mut k = Kernel::default();
        // x(t)=14t³-21t²+9t, y(t)=9t(1-t). The distinct roots
        // t=(1 ± sqrt(3/7))/2 both map to (1, 9/7).
        let profile = Curve::from(
            api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
                points: &[
                    Point3::new(0.0, 0.0, 0.0),
                    Point3::new(3.0, 3.0, 0.0),
                    Point3::new(-1.0, 3.0, 0.0),
                    Point3::new(2.0, 0.0, 0.0),
                ],
                knots: &[0.0, 1.0],
                knot_multiplicities: &[4, 4],
                weights: None,
                degree: 3,
                form: BSplineCurveForm::Unspecified,
            })
            .unwrap(),
        );
        let refs = [Some(&profile)];
        let result = CheckedLinearSweepProfile::check(&mut k, &refs).and_then(|checked| {
            checked.sweep(
                &mut k,
                &[Some(&profile)],
                Vec3::new(0.0, 0.0, 1.0),
                3.0,
                false,
            )
        });
        let error = result.expect_err("a crossing profile sweeps a crossing sheet");
        assert!(
            error.to_string().contains("profile curve crosses itself"),
            "{error}"
        );
    }

    /// A closed periodic cubic (unclamped, its seam at knots 3 and 7 inside the knot vector)
    /// meets itself only at that seam, so its linear sweep still builds.
    #[test]
    fn issue_33727_closed_periodic_profile_still_sweeps() {
        let mut k = Kernel::default();
        let square = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(4.0, 4.0, 0.0),
            Point3::new(0.0, 4.0, 0.0),
        ];
        let points: Vec<Point3> = square.iter().chain(&square[..3]).copied().collect();
        let knots: Vec<f64> = (0..11).map(f64::from).collect();
        let profile = Curve::from(
            api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
                points: &points,
                knots: &knots,
                knot_multiplicities: &[1; 11],
                weights: None,
                degree: 3,
                form: BSplineCurveForm::Unspecified,
            })
            .unwrap(),
        );
        let refs = [Some(&profile)];
        CheckedLinearSweepProfile::check(&mut k, &refs)
            .and_then(|checked| {
                checked.sweep(
                    &mut k,
                    &[Some(&profile)],
                    Vec3::new(0.0, 0.0, 1.0),
                    3.0,
                    false,
                )
            })
            .expect("a closed periodic profile sweeps");
    }

    #[test]
    fn issue_33727_rotated_side_adds_volume() {
        use crate::primitive::api_primitives::create_box;
        for radians in [1.0_f64, 2.0] {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
            let f = b
                .face_list()
                .iter()
                .copied()
                .find(|&f| {
                    let Some(SurfaceKind::Plane(p)) =
                        b.face(f).unwrap().surface.as_ref().map(Surface::kind)
                    else {
                        return false;
                    };
                    p.evaluate_normal().y.abs() > 0.9 && {
                        let edges =
                            crate::topology::face::p4::edges(&b, f, None, false, None).unwrap();
                        edges.iter().all(|&e| {
                            crate::query::edge::edge_vertices(&b, e)
                                .unwrap()
                                .iter()
                                .all(|&v| (b.vertex(v).unwrap().point.y - 10.0).abs() < 1e-9)
                        })
                    }
                })
                .unwrap();
            let faces = [Some(f)];
            non_manifold_rotational_sweep(
                &mut k,
                &mut b,
                None,
                Point3::new(0.0, 5.0, -3.0),
                Vec3::new(1.0, 0.0, 0.0),
                -radians.to_degrees(),
                true,
                false,
                SweepSelection {
                    faces: Some(&faces),
                    ..SweepSelection::default()
                },
            )
            .unwrap();
            let volume =
                crate::mass::integrator::properties::brep_volume_default(&k, &mut b, 1e-9).unwrap();
            // The radial segment (5,3)..(5,13) sweeps area
            // (194-34)/2 * angle = 80 * angle, across a width of 10.
            let want = 1000.0 + 800.0 * radians;
            assert!((volume - want).abs() < 1e-5, "{volume} vs {want}");
        }
    }

    /// A zero axis falls back to +Z, and a negative angle then turns the other way about
    /// it: the vertex (10, 0, 0) of the box `[0,10]^3` turned -90 degrees about the origin
    /// ends at (0, -10, 0), not at the box's own corner (0, 10, 0).
    #[test]
    fn issue_33727_negative_turn_about_a_zero_axis_keeps_its_direction() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let at = |b: &Brep, p: Point3| {
            b.vertex_list()
                .iter()
                .copied()
                .find(|&v| b.vertex(v).unwrap().point.distance(p) < 1e-6)
        };
        let v = at(&b, Point3::new(10.0, 0.0, 0.0)).unwrap();
        assert!(at(&b, Point3::new(0.0, -10.0, 0.0)).is_none());
        let vertices = [Some(v)];
        non_manifold_rotational_sweep(
            &mut k,
            &mut b,
            None,
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            -90.0,
            true,
            false,
            SweepSelection {
                vertices: Some(&vertices),
                ..SweepSelection::default()
            },
        )
        .unwrap();
        assert!(at(&b, Point3::new(0.0, -10.0, 0.0)).is_some());
    }

    fn circle() -> Curve {
        Curve::from(api_curves::create_circle(Point3::new(0.0, 0.0, 0.0), 2.0).expect("circle"))
    }

    fn line() -> Curve {
        Curve::from(
            api_curves::create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
                .expect("line"),
        )
    }

    fn hermite() -> Curve {
        let o = Point3::new(0.0, 0.0, 0.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        Curve::from(HermiteCurve::new(o, x, Point3::new(1.0, 1.0, 0.0), x, 3))
    }

    fn path() -> Curve {
        let pts = [0.0, 3.0, 7.0, 10.0].map(|z| Point3::new(0.0, 0.0, z));
        Curve::from(api_curves::create_curve(&pts).expect("path"))
    }

    fn invalid<T>(r: &Result<T>) -> bool {
        matches!(r, Err(SolidError::InvalidInput { .. }))
    }

    /// #30493: a taper extrusion without a draft takes main's path on any plane, the frame
    /// change only being for drafted ones: a 2 × 2 square tilted 1e-6 rad (within the snap
    /// to ±Z), 0.3 rad about x and 0.7 rad about (1, 2, 3), extruded 5 along its normal with
    /// a 0° draft, has the vertices, to the bit, of the same square built as main builds it
    /// (the normal snapped to ±Z within `EFF_ZERO_RAD`, no move).
    #[test]
    fn an_undrafted_taper_off_xy_is_built_as_on_main_to_the_bit() {
        let turned = |axis: Vec3, angle: f64| {
            let n = axis / axis.length();
            let (s, c) = (det::sin(angle), det::cos(angle));
            let turn = |p: Vec3| p * c + n.cross(p) * s + n * (n.dot(p) * (1.0 - c));
            (turn(Vec3::X), turn(Vec3::Y))
        };
        let points = |b: &Brep| -> Vec<[u64; 3]> {
            let mut p: Vec<[u64; 3]> = crate::topology::brep::p1::vertices(b, None)
                .unwrap()
                .into_iter()
                .map(|v| {
                    let q = crate::topology::vertex::point(b, v).unwrap();
                    [q.x.to_bits(), q.y.to_bits(), q.z.to_bits()]
                })
                .collect();
            p.sort_unstable();
            p
        };
        for (axis, angle) in [
            (Vec3::X, 1e-6),
            (Vec3::X, 0.3),
            (Vec3::new(1.0, 2.0, 3.0), 0.7),
        ] {
            let (u, v) = turned(axis, angle);
            let o = Point3::new(5.0, -3.0, 2.0);
            let at = |x: f64, y: f64| o + u * x + v * y;
            let corners = [at(0.0, 0.0), at(2.0, 0.0), at(2.0, 2.0), at(0.0, 2.0)];
            let curves: Vec<Curve> = (0..4)
                .map(|i| {
                    Curve::from(
                        api_curves::create_line_segment(corners[i], corners[(i + 1) % 4]).unwrap(),
                    )
                })
                .collect();
            let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
            let normal = u.cross(v);
            let mut k = Kernel::default();
            let TaperExtrude::Solid(got) = create_taper_extrude_along(
                &mut k,
                &refs,
                normal,
                5.0,
                0.0,
                3,
                OffsetCornerType::LinearExtension,
            )
            .unwrap() else {
                panic!("{angle}: refused")
            };
            // Main's path: copies, the snap, the build where the curves are.
            let mut k_main = Kernel::default();
            let copies = copy_curves_for_consuming_sweep(&k_main, &refs).unwrap();
            let mut n = if det::hypot(normal.x, normal.y) <= crate::math::EFF_ZERO_RAD {
                Vec3::new(0.0, 0.0, normal.z.signum())
            } else {
                normal
            };
            let (main, refusal) = PrimitiveModel::build_new(&mut k_main, |pc, model| {
                pc.create_taper_extrude_with_refusal(
                    model,
                    PrimitiveModel::MAIN,
                    copies,
                    5.0,
                    0.0,
                    3,
                    &mut n,
                    OffsetCornerType::LinearExtension,
                )
            })
            .unwrap();
            assert!(refusal.is_none(), "{angle}");
            assert_eq!(points(&got), points(&main), "{angle}");
            assert_eq!(
                (got.face_list().len(), got.edge_list().len()),
                (main.face_list().len(), main.edge_list().len()),
                "{angle}"
            );
        }
    }

    #[test]
    fn consuming_sweeps_copy_then_run_or_defer() {
        let mut k = Kernel::default();
        let (c, l, h) = (circle(), line(), hermite());
        let ok = [Some(&c), Some(&l)];
        let z = Vec3::new(0.0, 0.0, 1.0);
        let o = Point3::new(0.0, 0.0, 0.0);
        // the copies are made and the sweep runs (topology.brep_p4 is ported). The circle and
        // the line bound no planar region, so the start cap cannot be made: upstream went on
        // to the two open walls, the fork returns the cap's failure (c8f6a31, the curve
        // `CreateLinearSweep`'s `SER( pBrep->CreatePlanarFacesWith3DCurves(m_pRegion,
        // cr3DCurves, dTol, sStartFaces) )`). The capped body asked for does not exist: the
        // line is open (its ends differ) and lies inside the circle, so its swept wall is a
        // fin with a free edge inside the cylinder that no cap closes off. Main returned the
        // two uncapped walls (2, 7, 6) as a success.
        // (both centred on the origin: the circle's radius is its start's distance from it)
        let tolerance = crate::topology::brep::p3::new_brep(
            &mut k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .expect("brep")
        .tolerance();
        let radius = c
            .evaluate_point(&k, c.natural_interval().min())
            .expect("circle start")
            .length();
        let ends = l.natural_interval();
        let start = l.evaluate_point(&k, ends.min()).expect("start");
        let end = l.evaluate_point(&k, ends.max()).expect("end");
        assert!((end - start).length() > tolerance, "an open line");
        for p in [start, end] {
            assert!(p.length() < radius - tolerance, "{p:?} inside the circle");
        }
        let e = create_linear_sweep(&mut k, &ok, z, 10.0, true).expect_err("no cap");
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::NoPlaneThroughCurves {
                class: crate::error::ErrorKind::InvalidInput
            })
        );
        assert_eq!(
            e.root_cause().topology_failure(),
            Some(&TopologyFailure::LoopWithoutNormal)
        );
        // no profile curves and caps: no cap can be made either; upstream returned a
        // successful empty sweep, the fork returns the cap's failure (the same `SER`)
        let e = create_linear_sweep(&mut k, &[], z, 10.0, true).expect_err("empty sweep");
        assert_eq!(
            e.topology_failure(),
            Some(&TopologyFailure::NoPlaneThroughCurves {
                class: crate::error::ErrorKind::InvalidInput
            })
        );
        assert_eq!(
            e.root_cause().topology_failure(),
            Some(&TopologyFailure::NoCurveGiven)
        );
        assert!(invalid(&create_linear_sweep(
            &mut k,
            &[Some(&c), None],
            z,
            1.0,
            false
        )));
        // the circle around the axis sweeps a surface degenerate to a curve
        assert!(invalid(&create_rotational_sweep(
            &mut k, &ok, o, z, 90.0, false
        )));
        // the draft runs through the taper's merges (boolean.merge_p2 is ported)
        let b = create_draft_sweep(&mut k, &ok, 10.0, -5.0, true, 3).expect("draft sweep");
        assert_eq!(
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len()
            ),
            (2, 3, 2)
        );
        // no curves: CreateTaperExtrude's SM_ERR
        assert!(
            create_draft_sweep(&mut k, &[], 10.0, -5.0, false, 3).is_err_and(|e| !e.is_unported())
        );
        assert!(invalid(&create_draft_sweep(
            &mut k,
            &[None],
            10.0,
            5.0,
            false,
            0
        )));
        // SM_ERR of the Hermite curve's base Copy, before the later NULL is seen
        let err =
            create_rotational_sweep(&mut k, &[Some(&h), None], o, z, 90.0, false).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::BaseCurveMethod {
                method: BaseCurveMethod::Copy
            })
        );
        assert!(invalid(&create_taper_extrude(
            &mut k,
            &[],
            10.0,
            5.0,
            3,
            false
        )));
        assert!(invalid(&create_taper_extrude(
            &mut k,
            &[Some(&l), None],
            10.0,
            5.0,
            3,
            false
        )));
        let b = create_taper_extrude(&mut k, &ok, 10.0, 5.0, 3, true).expect("taper extrude");
        assert_eq!(
            (
                b.face_list().len(),
                b.edge_list().len(),
                b.vertex_list().len()
            ),
            (2, 3, 2)
        );
        assert!(invalid(&create_linear_sweep_with_repetitions(
            &mut k,
            &[],
            z,
            5.0,
            2,
            false
        )));
        // capped repeated sweeps need at least one repetition: SM_ERR, the caller's input
        assert!(
            create_linear_sweep_with_repetitions(&mut k, &ok, z, 5.0, 0, true).is_err_and(|e| {
                e.primitive_failure()
                    == Some(&crate::error::primitive::PrimitiveFailure::CappedSweepNoRepetition)
                    && e.kind() == crate::error::ErrorKind::InvalidInput
            })
        );
        assert!(invalid(&create_rotational_sweep_with_repetitions(
            &mut k,
            &[],
            o,
            z,
            5.0,
            2,
            false
        )));
        assert!(invalid(&create_rotational_sweep_with_repetitions(
            &mut k, &ok, o, z, 5.0, 2, false
        )));
    }

    /// A pipe whose radius reaches the centre of a bend in its path would fold its wall
    /// through itself on the inside of that bend, so it is refused (#13766). The ellipse
    /// with semi-axes 2 and 4 bends tightest at the ends of its long axis, with radius
    /// 2² / 4 = 1; the circle bends with radius 2 everywhere. Each refused radius is
    /// beyond the bend's, and each built one within it, by at least 1%.
    #[test]
    fn a_pipe_reaching_past_a_bend_centre_is_refused() {
        let mut k = Kernel::default();
        let ellipse = Curve::from(
            api_curves::create_ellipse(&k, Point3::new(0.0, 0.0, 0.0), 2.0, 4.0).expect("ellipse"),
        );
        for radius in [1.01, 1.5, 3.0, 5.0] {
            assert!(
                invalid(&create_pipe_sweep(&mut k, radius, Some(&ellipse), true)),
                "radius {radius}"
            );
        }
        let inside = create_pipe_sweep(&mut k, 0.99, Some(&ellipse), true).expect("pipe");
        assert!(crate::topology::brep::p2::is_manifold_solid(&inside).unwrap());

        let c = circle();
        assert!(invalid(&create_pipe_sweep(&mut k, 2.02, Some(&c), true)));
        let inside = create_pipe_sweep(&mut k, 1.98, Some(&c), true).expect("pipe");
        assert!(crate::topology::brep::p2::is_manifold_solid(&inside).unwrap());
    }

    #[test]
    fn pipe_and_planar_path_validate_then_run_or_defer() {
        let mut k = Kernel::default();
        let p = path();
        assert!(invalid(&create_pipe_sweep(&mut k, 1.0, None, true)));
        assert!(invalid(&create_pipe_sweep(&mut k, 0.0, Some(&p), true)));
        assert!(invalid(&create_pipe_sweep(&mut k, -1.0, Some(&p), false)));
        // a NaN radius passes the API's validation, and the profile circle refuses it:
        // upstream swept the missing circle to an empty B-rep, the fork returns the
        // circle's failure (c8f6a31, `CreatePipeSweep`'s `SER( SmCircle::CreateCanonical(
        // *pContext, sPlace, dPipeRadius, pCircle, &sDomain ) )`)
        let e = create_pipe_sweep(&mut k, f64::NAN, Some(&p), false).expect_err("nan pipe");
        assert!(
            matches!(
                e.curve_failure(),
                Some(CurveFailure::RadiusNotPositive { radius }) if radius.is_nan()
            ),
            "{e:?}"
        );
        let b = create_pipe_sweep(&mut k, 1.0, Some(&p), false).expect("pipe");
        assert_eq!(b.face_list().len(), 1);
        let capped = create_pipe_sweep(&mut k, 1.0, Some(&p), true).expect("capped pipe");
        assert!(crate::topology::brep::p2::is_manifold_solid(&capped).unwrap());

        let (c, l) = (circle(), line());
        assert!(invalid(&create_sweep_along_planar_path(
            &mut k,
            &[],
            &[&l],
            true,
            3
        )));
        assert!(invalid(&create_sweep_along_planar_path(
            &mut k,
            &[&c],
            &[],
            true,
            3
        )));
        assert!(invalid(&create_sweep_along_planar_path(
            &mut k,
            &[&c],
            &[&l],
            true,
            -1
        )));
        assert!(invalid(&create_sweep_along_planar_path(
            &mut k,
            &[&c],
            &[&l],
            true,
            4
        )));
        for caps in 0..=3 {
            let result = create_sweep_along_planar_path(&mut k, &[&c], &[&l], false, caps)
                .expect("planar path");
            let cap_count = (caps & 1) + ((caps >> 1) & 1);
            assert_eq!(
                (
                    result.face_list().len(),
                    result.edge_list().len(),
                    result.vertex_list().len()
                ),
                (1 + cap_count as usize, 3, 2)
            );
            assert_eq!(
                crate::topology::brep::p2::is_manifold_solid(&result).unwrap(),
                caps == 3
            );
        }
    }

    #[test]
    fn curve_sweeps_validate_then_run_or_defer() {
        let mut k = Kernel::default();
        let p = path();
        let c = circle();
        let opts = SweepOptions {
            cap_ends: true,
            ..SweepOptions::default()
        };
        assert!(invalid(&create_curve_sweep(
            &mut k,
            &[],
            Some(&p),
            None,
            None,
            None
        )));
        assert!(invalid(&create_curve_sweep(
            &mut k,
            &[Some(&c)],
            None,
            None,
            None,
            None
        )));
        let swept = create_curve_sweep(&mut k, &[Some(&c)], Some(&p), Some(&p), None, Some(&opts))
            .expect("capped curve sweep");
        assert!(crate::topology::brep::p2::is_manifold_solid(&swept.brep).unwrap());
        // no B-spline profile left once the NULL entry is skipped
        assert!(invalid(&create_curve_sweep(
            &mut k,
            &[None],
            Some(&p),
            None,
            None,
            None
        )));
        assert!(invalid(&create_curve_sweep_from_faces(
            &mut k,
            &[],
            Some(&p),
            None,
            None,
            None
        )));
        assert!(invalid(&create_curve_sweep_from_edges(
            &mut k,
            &[],
            Some(&p),
            None,
            None,
            None
        )));
    }

    /// The surface kinds of a B-rep's faces, in face order.
    fn face_kinds(b: &Brep) -> Vec<&'static str> {
        use crate::surface::surface::SurfaceKind;
        b.face_list()
            .iter()
            .map(
                |&f| match b.face(f).unwrap().surface.as_ref().unwrap().kind() {
                    SurfaceKind::Cone(c) if c.is_cylinder_class() => "cylinder",
                    SurfaceKind::Cone(_) => "cone",
                    SurfaceKind::Sphere(_) => "sphere",
                    SurfaceKind::Torus(_) => "torus",
                    SurfaceKind::Plane(_) => "plane",
                    SurfaceKind::SurfOfRevolution(_) => "revolution",
                    _ => "other",
                },
            )
            .collect()
    }

    #[test]
    fn a_whole_turn_of_a_profile_gives_each_curve_its_analytic_face() {
        // Not upstream (WR-448, #545): upstream makes an SmSurfOfRevolution of every
        // curve of a profile longer than one curve
        let mut k = Kernel::default();
        let seg =
            |a: Vec3, b: Vec3| Curve::from(BSplineCurve::create_line_segment(3, a, b).unwrap());
        let arc = |c: Vec3, x: Vec3, y: Vec3, r: f64, s: f64, e: f64| {
            Curve::from(
                BSplineCurve::create_circle_segment(
                    3,
                    &Axis2Placement::new(c, x, y),
                    r,
                    s,
                    e,
                    crate::nurbs::b_spline_curve::NurbCircleParam::Quadratic,
                )
                .unwrap(),
            )
        };
        // a drilled hole: its wall and the drill point
        let wall = seg(Vec3::new(2.0, 0.0, 5.0), Vec3::new(2.0, 0.0, 1.0));
        let point = seg(Vec3::new(2.0, 0.0, 1.0), Vec3::ZERO);
        // a dome on its disc
        let dome = arc(Vec3::ZERO, Vec3::X, Vec3::Z, 3.0, 0.0, 90.0);
        let rim = seg(Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0));
        // a torus from two half circles
        let outer = arc(Vec3::new(5.0, 0.0, 0.0), -Vec3::Z, Vec3::X, 1.0, 0.0, 180.0);
        let inner = arc(Vec3::new(5.0, 0.0, 0.0), Vec3::Z, -Vec3::X, 1.0, 0.0, 180.0);
        let b = create_rotational_sweep(
            &mut k,
            &[Some(&wall), Some(&point)],
            Vec3::ZERO,
            Vec3::Z,
            360.0,
            false,
        )
        .unwrap();
        assert_eq!(face_kinds(&b), ["cylinder", "cone"]);
        for (curves, expected) in [
            ([Some(&dome), Some(&rim)], ["sphere", "plane"]),
            ([Some(&outer), Some(&inner)], ["torus", "torus"]),
        ] {
            let b = create_rotational_sweep(&mut k, &curves, Vec3::ZERO, Vec3::Z, 360.0, false)
                .unwrap();
            assert_eq!(face_kinds(&b), expected);
            assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        }
    }

    /// A quarter disc of radius 20 turned a whole turn about z: a dome. Its arc is a
    /// sketch's arc through (20, 0), a rounded (14.142136, 14.142136) and (0, 20), whose
    /// centre (c, 0, c), c = 1.28e-6, is off the axis by far less than the B-rep
    /// tolerance (SolidCraft rig shell/4847, #1123).
    fn rounded_quarter_disc(k: &mut Kernel) -> Brep {
        let (c, r, a0) = (
            1.2846627950203038e-06,
            19.99999871533725,
            -6.42331438769116e-08,
        );
        let to_deg = 180.0 / std::f64::consts::PI;
        let arc = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::new(Vec3::new(c, 0.0, c), Vec3::X, Vec3::Z),
                r,
                a0 * to_deg,
                (a0 + 1.5707964552611844) * to_deg,
                crate::nurbs::b_spline_curve::NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let seg =
            |a: Vec3, b: Vec3| Curve::from(BSplineCurve::create_line_segment(3, a, b).unwrap());
        let rim = seg(Vec3::ZERO, Vec3::new(20.0, 0.0, 0.0));
        let axis = seg(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO);
        create_rotational_sweep(
            k,
            &[Some(&rim), Some(&arc), Some(&axis)],
            Vec3::ZERO,
            Vec3::Z,
            360.0,
            false,
        )
        .unwrap()
    }

    #[test]
    fn issue_1123_arc_centred_within_tolerance_of_the_axis_is_a_sphere_with_its_pole_on_it() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        let store = AttributeStore::default();
        let key_of = |_| ObjectKey(0);
        let attributes = PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        {
            let mut k = Kernel::default();
            let mut b = rounded_quarter_disc(&mut k);
            let dome = *b.face_list().last().unwrap();
            let surface = b.face(dome).unwrap().surface.as_ref().unwrap();
            let d = surface.natural_uv_domain_if_built();
            // the farthest the dome's surface strays from the sphere of radius 20 about the origin
            let mut stray = 0.0_f64;
            for i in 0..=8 {
                for j in 0..=8 {
                    let p = surface
                        .evaluate_point(&k, d.evaluate(f64::from(i) / 8.0, f64::from(j) / 8.0))
                        .unwrap();
                    stray = stray.max((p.length() - 20.0).abs());
                }
            }
            let pole_off = crate::topology::brep::p1::vertices(&b, None)
                .unwrap()
                .iter()
                .map(|&v| crate::topology::vertex::point(&b, v).unwrap())
                .filter(|p| p.z > 10.0)
                .map(|p| det::hypot(p.x, p.y))
                .fold(0.0, f64::max);
            // the rim vertex's distance from the axis
            let rim = crate::topology::brep::p1::vertices(&b, None)
                .unwrap()
                .iter()
                .map(|&v| crate::topology::vertex::point(&b, v).unwrap())
                .filter(|p| p.z <= 10.0)
                .map(|p| det::hypot(p.x, p.y))
                .fold(0.0, f64::max);
            // the fork's c4209ab test: of the NURB's rows at the ends of v, the one at the
            // top (z 20), its points' farthest from its first
            let surface = b.face(dome).unwrap().surface.as_ref().unwrap();
            let spread = match surface.kind() {
                SurfaceKind::Sphere(s) => {
                    let nurb = s.base().base().gw_nurb().unwrap();
                    let point = |i, j| {
                        let c = nurb.cpt(i, j).unwrap();
                        if c.w == crate::nurbs::math::NOW {
                            Vec3::new(c.x, c.y, c.z)
                        } else {
                            Vec3::new(c.x / c.w, c.y / c.w, c.z / c.w)
                        }
                    };
                    let j = if point(0, 0).z > 10.0 { 0 } else { nurb.m() };
                    (1..=nurb.n())
                        .map(|i| (point(i, j) - point(0, j)).length())
                        .fold(0.0, f64::max)
                }
                _ => f64::INFINITY,
            };
            let volume = brep_volume(&k, &mut b, 1e-8, &attributes).unwrap();
            // 2/3 pi 20^3
            let want = 2.0 / 3.0 * std::f64::consts::PI * 8000.0;
            // (upstream: the arc's own circle, a torus 1.28e-6 about the axis, off the sphere)
            assert_eq!(face_kinds(&b), ["plane", "sphere"]);
            assert!(stray <= 1e-9, "dome strays {stray} from its sphere");
            assert!(spread <= 1e-12, "pole row spread {spread}");
            assert!(pole_off <= 1e-12, "pole {pole_off} off the axis");
            assert!((rim - 20.0).abs() <= 1e-12, "rim radius {rim}");
            assert!((volume - want).abs() <= 1e-6 * want, "{volume} vs {want}");
            assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        }
    }

    /// WR-471 (the fork's c4209ab): a half circle of radius 5 whose centre, and so both
    /// ends, are 3e-7 off the axis (more than the fit tolerance, less than the B-rep
    /// tolerance 1e-6, so the sweep takes both ends to be on the axis), turned a whole
    /// turn.
    fn wr471_whole_sphere() -> (Kernel, Brep) {
        let mut k = Kernel::default();
        let off = 3e-7;
        let half = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::new(Vec3::new(off, 0.0, 0.0), -Vec3::Z, Vec3::X),
                5.0,
                0.0,
                180.0,
                crate::nurbs::b_spline_curve::NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let b = create_rotational_sweep(&mut k, &[Some(&half)], Vec3::ZERO, Vec3::Z, 360.0, false)
            .unwrap();
        (k, b)
    }

    /// The half circle of `wr471_whole_sphere`: as the fork does, the face is the sphere
    /// through the ends with its poles on the axis, not the B-spline surface of revolution
    /// with a 3e-7 parallel at each end. Its volume is checked apart, in
    /// `wr471_whole_sphere_volume`.
    #[test]
    fn wr471_half_circle_ending_within_tolerance_of_the_axis_is_a_whole_sphere() {
        use crate::mass::integrator::properties::brep_area;
        use crate::surface::surface::SurfaceKind;
        let (k, mut b) = wr471_whole_sphere();
        assert_eq!(face_kinds(&b), ["sphere"]);
        let counts = (
            b.face_list().len(),
            b.edge_list().len(),
            crate::topology::brep::p1::vertices(&b, None).unwrap().len(),
        );
        assert_eq!(counts, (1, 1, 2));
        let face = *b.face_list().first().unwrap();
        let surface = b.face(face).unwrap().surface.as_ref().unwrap();
        let SurfaceKind::Sphere(sphere) = surface.kind() else {
            panic!("a sphere")
        };
        let d = sphere.step_uv_domain();
        assert_eq!((d.min().y, d.max().y), (-90.0, 90.0));
        // the surface's poles (its natural corners) on the axis
        let n = surface.natural_uv_domain_if_built();
        for (u, v) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)] {
            let p = surface.evaluate_point(&k, n.evaluate(u, v)).unwrap();
            assert!(det::hypot(p.x, p.y) <= 1e-12, "pole {p:?} off the axis");
        }
        // the two vertices are the poles
        for v in crate::topology::brep::p1::vertices(&b, None).unwrap() {
            let p = crate::topology::vertex::point(&b, v).unwrap();
            assert!(det::hypot(p.x, p.y) <= 1e-12, "vertex {p:?} off the axis");
            assert!(
                (p.z.abs() - 5.0).abs() <= 1e-12,
                "vertex {p:?} not at a pole"
            );
        }
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
        let area = brep_area(&k, &mut b, 1e-8).unwrap();
        // 4 pi 5^2
        let want = 4.0 * std::f64::consts::PI * 25.0;
        assert!((area - want).abs() <= 1e-6 * want, "{area} vs {want}");
    }

    /// The volume of `wr471_whole_sphere`, 4/3 pi 5^3. WR-472's body-length error scale
    /// converges on the face at 1e-8 and 1e-10. This is separate from WR-471's placement of
    /// the sphere's poles.
    #[test]
    fn wr471_whole_sphere_volume() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        let store = AttributeStore::default();
        let key_of = |_| ObjectKey(0);
        let attributes = PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        for accuracy in [1e-8, 1e-10] {
            let (k, mut b) = wr471_whole_sphere();
            let volume = brep_volume(&k, &mut b, accuracy, &attributes).unwrap();
            let want = 4.0 / 3.0 * std::f64::consts::PI * 125.0;
            assert!(
                (volume - want).abs() <= accuracy * want,
                "accuracy={accuracy}: {volume} vs {want}"
            );
        }
    }

    /// #21673: the box `[0,10]³`'s face 0 is the plane `z = 0`, whose outward side is
    /// `-z`. A non-manifold sweep of it along `+z` (upstream's `TestSmNonManifoldSweep`,
    /// with direction `(0,0,1)` and `(0,0,3)`) would run 5 into the box, not into its
    /// infinite region, and build the slab `[0,10]² × [0,5]` whose four sides lie on the
    /// box's own side faces: it is refused, the box unchanged, with or without merging
    /// (merging builds the same 11-face body), and so is an oblique sweep into the box. Swept the other way, along
    /// its outward normal, the face builds the slab `[0,10]² × [-5,0]` on the box: 11
    /// faces, bounding box `[0,10]² × [-5,10]`, and the two solids' volumes add to
    /// 1000 + 500.
    #[test]
    fn issue_21673_a_face_swept_into_its_box_is_refused() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let origin = Point3::new(0.0, 0.0, 0.0);
        let sweep = |k: &mut Kernel, b: &mut Brep, dir: Vec3, dist: f64, merge: bool| {
            let face = Some(b.face_list()[0]);
            let faces = [face];
            let selection = SweepSelection {
                faces: Some(&faces),
                ..SweepSelection::default()
            };
            non_manifold_sweep(k, b, None, dir, dist, true, merge, selection)
        };
        for (dir, dist, merge) in [
            (Vec3::new(0.0, 0.0, 1.0), 5.0, false),
            (Vec3::new(0.0, 0.0, 3.0), 5.0, false),
            (Vec3::new(0.0, 0.0, -1.0), -5.0, false),
            (Vec3::new(0.0, 0.0, 1.0), 5.0, true),
            (Vec3::new(1.0, 0.0, 1.0), 5.0, false),
        ] {
            let mut b = create_box(&mut k, origin, 10.0, 10.0, 10.0).unwrap();
            let face = b.face_list()[0];
            let r = sweep(&mut k, &mut b, dir, dist, merge);
            let Err(e) = &r else {
                panic!("{dir:?} {dist} {merge}: {r:?}")
            };
            let Some(&SweepFailure::FaceSweptIntoBody {
                face: refused,
                depth,
                tolerance,
            }) = e.sweep_failure()
            else {
                panic!("{dir:?} {dist} {merge}: {e}")
            };
            assert_eq!(refused, face);
            let want = 5.0 * dir.z.abs() / dir.length();
            assert!((depth - want).abs() <= 1e-12, "{depth} vs {want}");
            assert!(tolerance > 0.0 && tolerance < 1e-3);
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
            assert_eq!(b.face_list().len(), 6, "the box is unchanged");
        }
        // the outward control
        let mut b = create_box(&mut k, origin, 10.0, 10.0, 10.0).unwrap();
        sweep(&mut k, &mut b, Vec3::new(0.0, 0.0, 1.0), -5.0, false).unwrap();
        assert_eq!(b.face_list().len(), 11);
        let bbox = crate::query::brep::calculate_bounding_box(
            &k,
            &mut b,
            crate::query::brep::BoundingBoxOptions::default(),
        )
        .unwrap();
        for (got, want) in [
            (bbox.min(), Point3::new(0.0, 0.0, -5.0)),
            (bbox.max(), Point3::new(10.0, 10.0, 10.0)),
        ] {
            // (the box is padded by the B-rep's tolerance)
            assert!((got - want).length() <= 1e-4, "{got:?} vs {want:?}");
        }
        let volume =
            crate::mass::integrator::properties::brep_volume_default(&k, &mut b, 1e-9).unwrap();
        assert!((volume - 1500.0).abs() <= 1e-6, "{volume}");
    }

    /// #22068: each edge of the box `[0,10]³` swept 5 along `+z` (`boolean.api_brep`'s
    /// `sweep_edge` sweeps edge 3, a top edge, which builds). A bottom edge (z 0) would build its face on the
    /// side face beside it, and a vertical edge would slide along itself: both are refused,
    /// the box unchanged. A top edge (z 10) leaves the box and builds a fin of area 50, a
    /// seventh face. Swept along `(0,-1,1)`, out through the side `y = 0`, the bottom edge
    /// on that side builds too.
    #[test]
    fn issue_22068_an_edge_swept_along_its_box_face_is_refused() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let origin = Point3::new(0.0, 0.0, 0.0);
        let sweep = |k: &mut Kernel, b: &mut Brep, edge: EdgeId, dir: Vec3| {
            let edges = [Some(edge)];
            let selection = SweepSelection {
                edges: Some(&edges),
                ..SweepSelection::default()
            };
            non_manifold_sweep(k, b, None, dir, 5.0, true, false, selection)
        };
        let midpoint = |b: &Brep, e: EdgeId| {
            let ends = crate::query::edge::edge_vertices(b, e).unwrap();
            assert_eq!(ends.len(), 2);
            (b.vertex(ends[0]).unwrap().point + b.vertex(ends[1]).unwrap().point) * 0.5
        };
        let count = create_box(&mut k, origin, 10.0, 10.0, 10.0)
            .unwrap()
            .edge_list()
            .len();
        assert_eq!(count, 12);
        // `sweep_edge`'s edge 3 is a top edge: its fin leaves the box, and it builds
        {
            let b = create_box(&mut k, origin, 10.0, 10.0, 10.0).unwrap();
            let mid = midpoint(&b, b.edge_list()[3]);
            assert!((mid.z - 10.0).abs() < 1e-9, "{mid:?}");
        }
        let (mut refused, mut built) = (0, 0);
        for i in 0..count {
            let mut b = create_box(&mut k, origin, 10.0, 10.0, 10.0).unwrap();
            let edge = b.edge_list()[i];
            let mid = midpoint(&b, edge);
            let r = sweep(&mut k, &mut b, edge, Vec3::new(0.0, 0.0, 1.0));
            if mid.z > 9.0 {
                r.unwrap_or_else(|e| panic!("top edge {i} at {mid:?}: {e}"));
                assert_eq!(b.face_list().len(), 7, "top edge {i}");
                built += 1;
                continue;
            }
            let Err(e) = &r else {
                panic!("edge {i} at {mid:?}: {r:?}")
            };
            let Some(&SweepFailure::EdgeSweptOntoBody {
                edge: named,
                outward,
                tolerance,
            }) = e.sweep_failure()
            else {
                panic!("edge {i} at {mid:?}: {e}")
            };
            assert_eq!(named, edge);
            assert!(outward.abs() <= 1e-12, "{outward}");
            assert!(tolerance > 0.0 && tolerance < 1e-3);
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
            assert_eq!(b.face_list().len(), 6, "the box is unchanged");
            refused += 1;
            // the bottom edge on the side y = 0, swept out through that side
            if mid.z < 1.0 && mid.y < 1.0 {
                let mut b = create_box(&mut k, origin, 10.0, 10.0, 10.0).unwrap();
                let edge = b.edge_list()[i];
                sweep(&mut k, &mut b, edge, Vec3::new(0.0, -1.0, 1.0))
                    .unwrap_or_else(|e| panic!("edge {i} swept out: {e}"));
                assert_eq!(b.face_list().len(), 7, "edge {i} swept out");
            }
        }
        assert_eq!((refused, built), (8, 4));
    }

    /// #22068: `boolean.api_brep`'s `rotational_sweep_face0` turns the box `[0,5]³`'s face
    /// 0, the plane `z = 0`, 90 degrees about the z axis: in its own plane, so it sweeps no
    /// volume and its edges' faces lie in that plane. It is refused, the box unchanged, as
    /// is an axis tilted by 1e-9 (the drift stays within the tolerance). Turned about the x
    /// axis instead, which lies in its plane, the face sweeps a quarter cylinder.
    #[test]
    fn issue_22068_a_face_turned_in_its_own_plane_is_refused() {
        use crate::primitive::api_primitives::create_box;
        let mut k = Kernel::default();
        let origin = Point3::new(0.0, 0.0, 0.0);
        let turn = |k: &mut Kernel, b: &mut Brep, axis: Vec3, angle: f64| {
            let faces = [Some(b.face_list()[0])];
            let selection = SweepSelection {
                faces: Some(&faces),
                ..SweepSelection::default()
            };
            non_manifold_rotational_sweep(k, b, None, origin, axis, angle, true, false, selection)
        };
        for axis in [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, -2.0),
            Vec3::new(1e-9, 0.0, 1.0),
        ] {
            let mut b = create_box(&mut k, origin, 5.0, 5.0, 5.0).unwrap();
            let face = b.face_list()[0];
            let r = turn(&mut k, &mut b, axis, 90.0);
            let Err(e) = &r else {
                panic!("{axis:?}: {r:?}")
            };
            let Some(&SweepFailure::FaceTurnedInItsPlane {
                face: refused,
                drift,
                tolerance,
            }) = e.sweep_failure()
            else {
                panic!("{axis:?}: {e}")
            };
            assert_eq!(refused, face);
            assert!(drift <= tolerance, "{drift} {tolerance}");
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
            assert_eq!(b.face_list().len(), 6, "the box is unchanged");
        }
        // the control: about the x axis, out of the box (z below 0)
        let mut b = create_box(&mut k, origin, 5.0, 5.0, 5.0).unwrap();
        turn(&mut k, &mut b, Vec3::new(1.0, 0.0, 0.0), -90.0).unwrap();
        assert!(b.face_list().len() > 6);
    }

    #[test]
    fn a_profile_smooth_across_its_joints_sweeps_one_wall() {
        let mut k = Kernel::default();
        // Two quadratic spans bending opposite ways: they meet with one tangent and one speed
        // (C1) and curvature of opposite sides, where upstream cut the profile and made a wall
        // face per span.
        let s_curve = api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
            points: &[
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 2.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(3.0, 2.0, 0.0),
            ],
            knots: &[0.0, 1.0, 2.0],
            knot_multiplicities: &[3, 1, 3],
            weights: None,
            degree: 2,
            form: BSplineCurveForm::Unspecified,
        })
        .unwrap();
        let (_, joints) = s_curve.calculate_continuities(&k, 0.5).unwrap();
        assert_eq!(joints.get(1), Some(&ContinuityType::C1), "{joints:?}");
        let profile = Curve::from(s_curve);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let body = create_linear_sweep(&mut k, &[Some(&profile)], z, 10.0, false).unwrap();
        assert_eq!(body.face_list().len(), 1, "one wall");
    }

    /// Hermite pieces of the circle of radius 1 about (70, 20) between the angles `at`, as
    /// Béziers joined at triple knots spaced by arc length (C1, as a sketch reads a fillet's
    /// rail): one cubic B-spline.
    fn hermite_arc(at: &[f64]) -> Curve {
        let c = Point3::new(70.0, 20.0, 0.0);
        let on = |t: f64| c + Vec3::new(det::cos(t), det::sin(t), 0.0);
        let tangent = |t: f64| Vec3::new(-det::sin(t), det::cos(t), 0.0);
        let mut points = vec![on(at[0])];
        let mut knots = vec![0.0];
        let mut multiplicities = vec![4];
        let mut s = 0.0;
        for w in at.windows(2) {
            let h = w[1] - w[0];
            points.push(on(w[0]) + tangent(w[0]) * (h / 3.0));
            points.push(on(w[1]) - tangent(w[1]) * (h / 3.0));
            points.push(on(w[1]));
            s += h;
            knots.push(s);
            multiplicities.push(3);
        }
        *multiplicities.last_mut().unwrap() = 4;
        Curve::from(
            api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
                points: &points,
                knots: &knots,
                knot_multiplicities: &multiplicities,
                weights: None,
                degree: 3,
                form: BSplineCurveForm::Unspecified,
            })
            .unwrap(),
        )
    }

    #[test]
    fn a_profile_with_a_piece_shorter_than_its_bend_shows_sweeps_one_wall() {
        // T-4536 (tangency-labs/solidcore#3539): a sketch over a round's edge held a Hermite
        // piece 1.5e-4 long between pieces of 0.5. Any piece that short lies within a
        // thousandth of the tolerance of its chord (c^2 / 8r = 2.8e-9 here), so it was taken
        // for a line, cut off at both ends, and swept into a sliver wall 1.5e-4 wide with an
        // edge that short at each end. It bends as its neighbours do: one wall.
        let mut k = Kernel::default();
        let profile = hermite_arc(&[0.0, 0.5, 0.5 + 1.5e-4, 1.0 + 1.5e-4]);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let body = create_linear_sweep(&mut k, &[Some(&profile)], z, 10.0, false).unwrap();
        assert_eq!(body.face_list().len(), 1, "one wall");
    }

    #[test]
    fn a_straight_piece_between_curved_ones_still_sweeps_its_own_plane() {
        // A straight cubic span (its control points evenly along a line) between two curved
        // ones, tangent to both: the joints next to the line are cut, so it sweeps into a plane.
        let mut k = Kernel::default();
        let curve = api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
            points: &[
                Point3::new(-3.0, -3.0, 0.0),
                Point3::new(-2.0, -1.0, 0.0),
                Point3::new(-1.0, 0.0, 0.0),
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(3.0, 0.0, 0.0),
                Point3::new(4.0, 0.0, 0.0),
                Point3::new(5.0, 1.0, 0.0),
                Point3::new(5.0, 3.0, 0.0),
            ],
            knots: &[0.0, 1.0, 2.0, 3.0],
            knot_multiplicities: &[4, 3, 3, 4],
            weights: None,
            degree: 3,
            form: BSplineCurveForm::Unspecified,
        })
        .unwrap();
        let profile = Curve::from(curve);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let body = create_linear_sweep(&mut k, &[Some(&profile)], z, 10.0, false).unwrap();
        assert_eq!(body.face_list().len(), 3, "a wall, a plane and a wall");
    }

    #[test]
    fn a_profile_whose_speed_jumps_at_a_tangent_joint_sweeps_one_wall() {
        let mut k = Kernel::default();
        // Two cubic pieces along one tangent at their joint, the second three times as fast
        // there (G1, not C1): the curve is smooth, so the wall is one face.
        let curve = api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
            points: &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(2.0, 1.0, 0.0),
                Point3::new(3.0, 1.0, 0.0),
                Point3::new(6.0, 1.0, 0.0),
                Point3::new(7.0, 0.0, 0.0),
                Point3::new(8.0, -1.0, 0.0),
            ],
            knots: &[0.0, 1.0, 2.0],
            knot_multiplicities: &[4, 3, 4],
            weights: None,
            degree: 3,
            form: BSplineCurveForm::Unspecified,
        })
        .unwrap();
        let (_, joints) = curve.calculate_continuities(&k, 0.5).unwrap();
        assert!(
            matches!(joints.get(1), Some(c) if (*c as i32) >= (ContinuityType::G1 as i32) && (*c as i32) < (ContinuityType::C1 as i32)),
            "{joints:?}"
        );
        let profile = Curve::from(curve);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let body = create_linear_sweep(&mut k, &[Some(&profile)], z, 10.0, false).unwrap();
        assert_eq!(body.face_list().len(), 1, "one wall");
    }

    #[test]
    fn a_line_and_a_tangent_arc_in_one_spline_still_sweep_a_plane_and_a_cylinder() {
        let mut k = Kernel::default();
        // A straight span then a quarter circle of radius 5 leaving along it (G1 at the
        // joint), in one rational quadratic B-spline: the joint is next to a line and an arc,
        // so it is cut as before and each sweeps into its own analytic wall.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let curve = api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
            points: &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(2.5, 0.0, 0.0),
                Point3::new(5.0, 0.0, 0.0),
                Point3::new(10.0, 0.0, 0.0),
                Point3::new(10.0, 5.0, 0.0),
            ],
            knots: &[0.0, 1.0, 2.0],
            knot_multiplicities: &[3, 2, 3],
            weights: Some(&[1.0, 1.0, 1.0, w, 1.0]),
            degree: 2,
            form: BSplineCurveForm::Unspecified,
        })
        .unwrap();
        let profile = Curve::from(curve);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let body = create_linear_sweep(&mut k, &[Some(&profile)], z, 10.0, false).unwrap();
        assert_eq!(body.face_list().len(), 2, "a plane and a cylinder");
    }

    #[test]
    fn a_profile_with_corners_still_sweeps_a_wall_per_side() {
        let mut k = Kernel::default();
        // A triangle of three straight cubic pieces: it turns at each joint (C0).
        let corners = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(9.0, 0.0, 0.0),
            Point3::new(0.0, 9.0, 0.0),
        ];
        let mut points = vec![corners[0]];
        for i in 0..3 {
            let (a, b) = (corners[i], corners[(i + 1) % 3]);
            points.push(a + (b - a) * (1.0 / 3.0));
            points.push(a + (b - a) * (2.0 / 3.0));
            points.push(b);
        }
        let triangle = Curve::from(
            api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
                points: &points,
                knots: &[0.0, 1.0, 2.0, 3.0],
                knot_multiplicities: &[4, 3, 3, 4],
                weights: None,
                degree: 3,
                form: BSplineCurveForm::Unspecified,
            })
            .unwrap(),
        );
        let z = Vec3::new(0.0, 0.0, 1.0);
        let body = create_linear_sweep(&mut k, &[Some(&triangle)], z, 10.0, true).unwrap();
        assert_eq!(body.face_list().len(), 5, "three walls and two caps");
    }

    /// solidcore#3659: a square with a sliver hole (a triangle 20 long and 3e-6 wide,
    /// whose last line ends 5e-6 from where its first starts) extrudes 10 mm. Its end
    /// cap's plane, 10 mm above the sketch, is the sketch's, so the sweep is a solid
    /// with a wall per line and two caps.
    #[test]
    fn issue_3659_a_square_with_a_sliver_hole_extrudes() {
        let mut k = Kernel::default();
        let segment = |a: [f64; 2], b: [f64; 2]| {
            Curve::from(
                api_curves::create_line_segment(
                    Point3::new(a[0], a[1], 0.0),
                    Point3::new(b[0], b[1], 0.0),
                )
                .expect("line"),
            )
        };
        let profile = [
            segment([-100.0, -100.0], [100.0, -100.0]),
            segment([100.0, -100.0], [100.0, 100.0]),
            segment([100.0, 100.0], [-100.0, 100.0]),
            segment([-100.0, 100.0], [-100.0, -100.0]),
            segment([60.0, 20.0], [80.0, 20.0]),
            segment([80.0, 20.0], [70.0, 20.0 + 3e-6]),
            segment([70.0, 20.0 + 3e-6], [60.0, 20.0 + 5e-6]),
        ];
        let curves: Vec<Option<&Curve>> = profile.iter().map(Some).collect();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let mut body = create_linear_sweep(&mut k, &curves, z, 10.0, true).unwrap();
        // A wall per line and two caps; a bottom, a top and a side edge per line; a
        // bottom and a top vertex per line end.
        assert_eq!(body.face_list().len(), 9, "seven walls and two caps");
        assert_eq!(body.edge_list().len(), 21);
        assert_eq!(body.vertex_list().len(), 14);
        assert!(crate::topology::brep::p2::is_manifold_solid(&body).unwrap());
        let check = crate::topology::brep::validation::check_brep(
            &mut k,
            &mut body,
            crate::topology::brep::validation::CheckLevel::Level0,
        )
        .unwrap();
        assert!(check.is_valid(), "{:?}", check.lines());
    }
    #[test]
    fn crossing_bspline_profile_is_refused_before_prevalidated_sweep() {
        let mut k = Kernel::default();
        // x(t)=14t³-21t²+9t, y(t)=9t(1-t): the distinct parameters
        // (1 ± sqrt(3/7))/2 both give (1, 9/7).
        let profile = Curve::from(
            api_curves::create_canonical_curve(&api_curves::CanonicalCurveParams {
                points: &[
                    Point3::new(0.0, 0.0, 0.0),
                    Point3::new(3.0, 3.0, 0.0),
                    Point3::new(-1.0, 3.0, 0.0),
                    Point3::new(2.0, 0.0, 0.0),
                ],
                knots: &[0.0, 1.0],
                knot_multiplicities: &[4, 4],
                weights: None,
                degree: 3,
                form: BSplineCurveForm::Unspecified,
            })
            .unwrap(),
        );
        let refs = [Some(&profile)];
        let err = validate_linear_sweep_profile(&mut k, &refs).unwrap_err();
        assert!(err.to_string().contains("profile curve crosses itself"));
        assert!(CheckedLinearSweepProfile::check(&mut k, &refs).is_err());
    }

    #[test]
    fn checked_profile_sweeps_multiple_segments() {
        let mut k = Kernel::default();
        let profile = Curve::from(
            api_curves::create_line_segment(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))
                .unwrap(),
        );
        let refs = [Some(&profile)];
        let checked = CheckedLinearSweepProfile::check(&mut k, &refs).unwrap();
        for distance in [2.0, 3.0] {
            let body = checked
                .sweep(&mut k, &refs, Vec3::new(0.0, 0.0, 1.0), distance, false)
                .unwrap();
            assert_eq!(body.face_list().len(), 1);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
