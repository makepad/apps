
    use super::*;
    use crate::curve::curve::CurveKind;
    use crate::math::det;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{gamma, CPoint};
    use crate::surface::torus::TorusOptions;

    fn frame(z: f64) -> Axis2Placement {
        Axis2Placement::new(Point3::new(0.0, 0.0, z), Vec3::X, Vec3::Y)
    }

    fn sphere(k: &Kernel, radius: f64) -> Surface {
        Surface::from(Sphere::create_canonical(k, &frame(0.0), radius).unwrap())
    }

    /// The torus about the z axis through the origin, major radius 10, minor radius 3.
    fn torus(k: &Kernel) -> Surface {
        let t = Torus::create_canonical(k, &frame(0.0), 10.0, 3.0, TorusOptions::default(), None)
            .unwrap();
        assert!(t.base().planar_generator);
        Surface::from(t)
    }

    /// The cylinder of `radius` about the z axis from z = -20 to 20.
    fn cylinder(k: &Kernel, radius: f64) -> Surface {
        let mut c = Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, -20.0),
            Vec3::X,
            Vec3::Y,
            radius,
            0.0,
            360.0,
            40.0,
            false,
            false,
            false,
        );
        c.make_nurb(k).unwrap();
        let s = Surface::from(c);
        assert_eq!(s.type_code(), CYLINDER_TYPE);
        s
    }

    /// The cone about the z axis whose radius is `10 + z`, from z = -5 to 5.
    fn cone(k: &Kernel) -> Surface {
        let mut c = Cone::new_bounded(
            Point3::new(0.0, 0.0, -5.0),
            Vec3::X,
            Vec3::Y,
            5.0,
            15.0,
            0.0,
            360.0,
            10.0,
            false,
            false,
            false,
        );
        c.make_nurb(k).unwrap();
        let s = Surface::from(c);
        assert_eq!(s.type_code(), CONE_TYPE);
        s
    }

    /// The surface of revolution of the line x = `x` from z = -5 to 5 about the z axis.
    fn revolved_line(k: &Kernel, x: f64) -> Surface {
        let line = NurbCurve::new(
            vec![
                CPoint::new(x, 0.0, -5.0, 1.0),
                CPoint::new(x, 0.0, 5.0, 1.0),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let mut r = SurfOfRevolution::new(
            k,
            Curve::from(BSplineCurve::from_nurb(line, 1, false)),
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 1.0),
            false,
        )
        .unwrap();
        assert!(r.planar_generator());
        r.make_nurb(k).unwrap();
        Surface::from(r)
    }

    #[test]
    fn ssi_derivative_order_bitwise_equality() {
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let plane = Surface::from(Plane::from_normal(Point3::ZERO, Vec3::Z));
        let offset = Surface::from(OffsetSurface::new(&k, 0.25, sphere(&k, 2.0), true, 0).unwrap());
        let ball_sphere = sphere(&k, 2.0);
        let SurfaceKind::Sphere(ball_sphere) = ball_sphere.kind() else {
            panic!("sphere fixture");
        };
        let ball = BallPatch::create(ball_sphere.base().base(), Point3::ZERO, 2.0).unwrap();
        let surfaces = [
            ("ball patch", Surface::from(ball)),
            ("plane", plane),
            ("cylinder", cylinder(&k, 2.0)),
            ("cone", cone(&k)),
            ("sphere", sphere(&k, 2.0)),
            ("torus", torus(&k)),
            ("revolution", revolved_line(&k, 2.0)),
            (
                "curve bounded",
                Surface::from(
                    CurveBoundedSurface::new(sphere(&k, 2.0), Vec::new(), Vec::new(), true)
                        .unwrap(),
                ),
            ),
            (
                "STEP",
                Surface::from(StepSurface::new(sphere(&k, 2.0), true).unwrap()),
            ),
            (
                "extrusion",
                Surface::from(
                    SurfOfExtrusion::create_canonical(
                        &k,
                        Curve::from(
                            crate::primitive::api_curves::create_line_segment(
                                Point3::ZERO,
                                Point3::new(2.0, 0.0, 0.0),
                            )
                            .unwrap(),
                        ),
                        Vec3::Z,
                    )
                    .unwrap(),
                ),
            ),
            ("offset", offset),
        ];
        for (kind, surface) in surfaces {
            let domain = surface.natural_uv_domain_with_nurb(&k).unwrap();
            for u in [0.0, 0.25, 0.37, 0.5, 0.75, 1.0] {
                for v in [0.0, 0.25, 0.61, 0.75, 1.0] {
                    let uv = domain.evaluate(u, v);
                    for side in [Side::Left, Side::Right] {
                        let flags = EvaluateFlags {
                            u_side: side,
                            v_side: side,
                            only_upper_half: true,
                            non_zero_tangents: true,
                        };
                        let first = surface.evaluate(&k, uv, 1, 1, flags).unwrap();
                        let second = surface.evaluate(&k, uv, 2, 2, flags).unwrap();
                        for (i, j) in [(0, 0), (1, 0), (0, 1)] {
                            let a = first[i][j];
                            let b = second[i][j];
                            assert_eq!(
                                [a.x.to_bits(), a.y.to_bits(), a.z.to_bits()],
                                [b.x.to_bits(), b.y.to_bits(), b.z.to_bits()],
                                "kind={kind}, uv={uv:?}, side={side:?}, entry=({i},{j})"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The curves' points at nine parameters each, to compare two results bit for bit.
    fn points(k: &Kernel, out: &SurfaceIntersection) -> Vec<Vec<Point3>> {
        out.curves_3d
            .iter()
            .map(|c| {
                let ivl = c.natural_interval();
                (0..9)
                    .map(|i| {
                        let t = ivl.min() + (ivl.max() - ivl.min()) * f64::from(i) / 8.0;
                        c.evaluate_point(k, t).unwrap()
                    })
                    .collect()
            })
            .collect()
    }

    /// What is wrong with the intersection of `a` and `b` in either order, against circles
    /// about the z axis, one at each `(z, rho)` of `want` (from the closed form): each a
    /// whole analytic circle (the special case ran, not the general intersector, whose
    /// curves are traced B-splines) crossing the surfaces, the same bit for bit in both
    /// orders.
    fn circle_failures(
        k: &Kernel,
        what: &str,
        a: &Surface,
        b: &Surface,
        want: &[(f64, f64)],
    ) -> Vec<String> {
        typed_circle_failures(k, what, a, b, want, TsectCurveType::Crossing)
    }

    /// [`circle_failures`] with each circle of type `ty`.
    fn typed_circle_failures(
        k: &Kernel,
        what: &str,
        a: &Surface,
        b: &Surface,
        want: &[(f64, f64)],
        ty: TsectCurveType,
    ) -> Vec<String> {
        let mut failures = Vec::new();
        let (da, db) = (
            a.natural_uv_domain_with_nurb(k).unwrap(),
            b.natural_uv_domain_with_nurb(k).unwrap(),
        );
        let ab = a
            .global_surface_intersect(k, &da, b, &db, [false; 2], None, None)
            .unwrap();
        let ba = b
            .global_surface_intersect(k, &db, a, &da, [false; 2], None, None)
            .unwrap();
        // A loose bound, not a derived one: the hand values and the circles' centres, radii
        // and rational evaluation are each some dozens of rounded operations on coordinates
        // below 20 (the largest measured distance is 3.6e-15).
        let bound = gamma(32) * 20.0;
        for (order, out) in [("first", &ab), ("second", &ba)] {
            let kinds: Vec<_> = out
                .curves_3d
                .iter()
                .map(|c| matches!(c.kind(), CurveKind::Ellipse(_)))
                .collect();
            if kinds != vec![true; want.len()] {
                failures.push(format!("{what}, {order} order: analytic circles {kinds:?}"));
                continue;
            }
            if out.curve_types != vec![ty; want.len()] {
                failures.push(format!("{what}, {order} order: {:?}", out.curve_types));
            }
            let mut curves = points(k, out);
            curves.sort_by(|x, y| x[0].z.total_cmp(&y[0].z));
            for (curve, &(z, rho)) in curves.iter().zip(want) {
                // on the circle: each point's height and distance from the axis
                let off = curve
                    .iter()
                    .map(|p| (p.z - z).abs().max((det::hypot(p.x, p.y) - rho).abs()))
                    .fold(0.0f64, f64::max);
                eprintln!("{what}, {order} order: circle at z {z}, rho {rho}: off {off:e}");
                // the whole circle: closed, and no half turn between two of its points
                let (first, last) = (curve[0], curve[curve.len() - 1]);
                let mut angles: Vec<f64> = curve.iter().map(|p| det::atan2(p.y, p.x)).collect();
                angles.sort_by(f64::total_cmp);
                let gap = angles.windows(2).map(|w| w[1] - w[0]).fold(
                    angles[0] + 2.0 * core::f64::consts::PI - angles[angles.len() - 1],
                    f64::max,
                );
                if off > bound || first.distance(last) > bound || gap >= core::f64::consts::PI {
                    failures.push(format!(
                        "{what}, {order} order: circle at z {z}, rho {rho}: {off:e} off it,                          ends {:e} apart, largest angle gap {gap}",
                        first.distance(last)
                    ));
                }
            }
        }
        // the same special case in either order: the same curves bit for bit (the UV curves
        // of these cases are all `None`, so their swap is not seen here)
        if points(k, &ab) != points(k, &ba)
            || ab.curve_types != ba.curve_types
            || ab.deviations != ba.deviations
        {
            failures.push(format!("{what}: the two orders differ"));
        }
        failures
    }

    /// A sphere or torus meets a cylinder, a cone, a sphere or a surface of revolution
    /// about its own axis in the same exact circles whichever surface comes first.
    #[test]
    fn coaxial_sphere_and_torus_pairs_take_their_closed_form_in_either_order() {
        let k = Kernel::default();
        let mut failures = Vec::new();
        // sphere x² + y² + z² = 25 and cylinder rho = 3: z = ±4
        failures.extend(circle_failures(
            &k,
            "sphere/cylinder",
            &sphere(&k, 5.0),
            &cylinder(&k, 3.0),
            &[(-4.0, 3.0), (4.0, 3.0)],
        ));
        // the torus (rho - 10)² + z² = 9 and rho = 12: z = ±√5
        let s5 = 5.0f64.sqrt();
        failures.extend(circle_failures(
            &k,
            "torus/cylinder",
            &torus(&k),
            &cylinder(&k, 12.0),
            &[(-s5, 12.0), (s5, 12.0)],
        ));
        failures.extend(circle_failures(
            &k,
            "torus/revolved line",
            &torus(&k),
            &revolved_line(&k, 12.0),
            &[(-s5, 12.0), (s5, 12.0)],
        ));
        // and rho = 10 + z: 2z² = 9
        let h = 3.0 / 2.0f64.sqrt();
        failures.extend(circle_failures(
            &k,
            "torus/cone",
            &torus(&k),
            &cone(&k),
            &[(-h, 10.0 - h), (h, 10.0 + h)],
        ));
        // and rho² + z² = 100: 20 rho - 100 = 91
        let rho: f64 = 191.0 / 20.0;
        let z = (100.0 - rho * rho).sqrt();
        failures.extend(circle_failures(
            &k,
            "torus/sphere",
            &torus(&k),
            &sphere(&k, 10.0),
            &[(-z, rho), (z, rho)],
        ));
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// A sphere and a cylinder of its radius about one axis touch along the sphere's
    /// equator, and the torus touches the cylinders rho = 13 and rho = 7 and the revolved
    /// line x = 13 along its outer and inner equators: each pair meets in one circle at
    /// z = 0, typed `Tangent`, the same in either order.
    #[test]
    fn coaxial_tangent_pairs_give_one_tangent_circle_in_either_order() {
        let k = Kernel::default();
        let mut failures = Vec::new();
        // x² + y² + z² = 25 and rho = 5: z² = 0
        failures.extend(typed_circle_failures(
            &k,
            "sphere/cylinder of its radius",
            &sphere(&k, 5.0),
            &cylinder(&k, 5.0),
            &[(0.0, 5.0)],
            TsectCurveType::Tangent,
        ));
        // (rho - 10)² + z² = 9 and rho = 10 ± 3: z² = 0
        for (what, other, rho) in [
            ("torus/cylinder outside", cylinder(&k, 13.0), 13.0),
            ("torus/cylinder inside", cylinder(&k, 7.0), 7.0),
            ("torus/revolved line outside", revolved_line(&k, 13.0), 13.0),
        ] {
            failures.extend(typed_circle_failures(
                &k,
                what,
                &torus(&k),
                &other,
                &[(0.0, rho)],
                TsectCurveType::Tangent,
            ));
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// A cylinder of radius a = 2.655 about the line through the centre of the sphere of
    /// radius R = 52.5 at polar angle 0.25 in the sphere's seam plane (y = 0) meets the
    /// sphere in one whole circle, which crosses the seam's half plane (x > 0) at polar angles
    /// 0.25 ± α, sin α = a / R. The circle starts at one of those two points in either order,
    /// though the cylinder's own circles start off the seam (its x axis is the y axis): a
    /// start off the seam left a vertex of its own on a face's rim (a sphere patch thickened
    /// across its seam, SolidCraft's `thicken_a_sphere_patch_across_its_faces_seam`).
    #[test]
    fn a_whole_circle_on_a_sphere_starts_on_its_seam() {
        let k = Kernel::default();
        let (r, a, polar) = (52.5f64, 2.655f64, 0.25f64);
        let dir = Vec3::new(det::sin(polar), 0.0, det::cos(polar));
        let mut c = Cone::new_cylinder_bounded(
            Point3::ZERO + dir * (r - 20.0),
            Vec3::Y,
            dir.cross(Vec3::Y),
            a,
            0.0,
            360.0,
            40.0,
            false,
            false,
            false,
        );
        c.make_nurb(&k).unwrap();
        let tube = Surface::from(c);
        assert_eq!(tube.type_code(), CYLINDER_TYPE);
        let ball = sphere(&k, r);
        let alpha = det::asin(a / r);
        let seam_points = [polar - alpha, polar + alpha]
            .map(|p| Point3::new(r * det::sin(p), 0.0, r * det::cos(p)));
        // A loose bound, not a derived one: the hand points and the circle's frame are some
        // dozens of rounded operations on coordinates below 60 (measured: 1.3e-13).
        let bound = gamma(64) * 60.0;
        let (db, dt) = (
            ball.natural_uv_domain_with_nurb(&k).unwrap(),
            tube.natural_uv_domain_with_nurb(&k).unwrap(),
        );
        let mut failures = Vec::new();
        for (order, out) in [
            (
                "sphere first",
                ball.global_surface_intersect(&k, &db, &tube, &dt, [false; 2], None, None),
            ),
            (
                "cylinder first",
                tube.global_surface_intersect(&k, &dt, &ball, &db, [false; 2], None, None),
            ),
        ] {
            let out = out.unwrap();
            let [curve] = out.curves_3d.as_slice() else {
                failures.push(format!("{order}: {} curves", out.curves_3d.len()));
                continue;
            };
            assert!(matches!(curve.kind(), CurveKind::Ellipse(_)), "{order}");
            let ivl = curve.natural_interval();
            let (start, end) = (
                curve.evaluate_point(&k, ivl.min()).unwrap(),
                curve.evaluate_point(&k, ivl.max()).unwrap(),
            );
            let off = seam_points
                .iter()
                .map(|p| p.distance(start))
                .fold(f64::INFINITY, f64::min);
            eprintln!("{order}: start {start:?}, {off:e} from the nearer seam point");
            if off > bound || start.distance(end) > bound {
                failures.push(format!(
                    "{order}: starts at {start:?}, {off:e} from the seam points {seam_points:?}"
                ));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// `join_touching_loops` before its starts were memoized and its loops boxed: every pair
    /// of loops compares every pair of starts, each evaluated again.
    #[allow(clippy::too_many_arguments)]
    fn join_touching_loops_reference(
        k: &Kernel,
        curves: &[Curve],
        ordered: &mut Vec<usize>,
        loop_counts: &mut Vec<usize>,
        orients: &mut Vec<OrientType>,
        outer_loop_counts: &mut Vec<usize>,
        tol_3d: f64,
    ) -> Result<()> {
        let mut sets: Vec<Vec<Vec<(usize, OrientType)>>> = Vec::new();
        let (mut curve, mut lp) = (0usize, 0usize);
        for &loops in outer_loop_counts.iter() {
            let mut set = Vec::new();
            for _ in 0..loops {
                let count = loop_counts[lp];
                lp += 1;
                let mut members = Vec::new();
                for _ in 0..count {
                    members.push((ordered[curve], orients[curve]));
                    curve += 1;
                }
                set.push(members);
            }
            sets.push(set);
        }
        let start = |(index, orient): (usize, OrientType)| -> Result<Point3> {
            let c = &curves[index];
            let ivl = c.natural_interval();
            let t = if orient == OrientType::Same {
                ivl.min()
            } else {
                ivl.max()
            };
            c.evaluate_point(k, t)
        };
        let mut joined = false;
        for set in &mut sets {
            let mut found = true;
            while found {
                found = false;
                let mut join = None;
                'search: for (aa, loop_a) in set.iter().enumerate() {
                    for (bb, loop_b) in set.iter().enumerate().skip(aa + 1) {
                        for (ia, &curve_a) in loop_a.iter().enumerate() {
                            let a = start(curve_a)?;
                            for (ib, &curve_b) in loop_b.iter().enumerate() {
                                if a.distance(start(curve_b)?) >= tol_3d {
                                    continue;
                                }
                                join = Some((aa, bb, ia, ib));
                                break 'search;
                            }
                        }
                    }
                }
                if let Some((aa, bb, ia, ib)) = join {
                    let loop_b = set.remove(bb);
                    let loop_a = &mut set[aa];
                    let rest = loop_a.split_off(ia);
                    loop_a.extend(loop_b.iter().skip(ib).copied());
                    loop_a.extend(loop_b.iter().take(ib).copied());
                    loop_a.extend(rest);
                    found = true;
                    joined = true;
                }
            }
        }
        if !joined {
            return Ok(());
        }
        ordered.clear();
        orients.clear();
        loop_counts.clear();
        outer_loop_counts.clear();
        for set in &sets {
            outer_loop_counts.push(set.len());
            for members in set {
                loop_counts.push(members.len());
                for &(index, orient) in members {
                    ordered.push(index);
                    orients.push(orient);
                }
            }
        }
        Ok(())
    }

    /// The memoized, boxed `join_touching_loops` joins exactly the loops (in the same order,
    /// with the same outputs) its plain pairwise search joined: on a grid of separate square
    /// holes (no join; the boxes pass most pairs over), on holes touching the outer loop or
    /// each other at a corner (one or several joins, chained), on starts that are not
    /// finite, and at tolerances where nothing may be passed over.
    #[test]
    fn join_touching_loops_matches_the_pairwise_search() {
        type Case = (Vec<Curve>, Vec<Vec<Vec<(usize, OrientType)>>>);
        let k = Kernel::default();
        let line = |a: (f64, f64), b: (f64, f64)| {
            Curve::from(
                crate::primitive::api_curves::create_line_segment(
                    Point3::new(a.0, a.1, 0.0),
                    Point3::new(b.0, b.1, 0.0),
                )
                .unwrap(),
            )
        };
        // a square loop's curves, counter-clockwise or clockwise (the orientations of a
        // clockwise loop run every curve backwards)
        let square = |curves: &mut Vec<Curve>, x: f64, y: f64, w: f64, cw: bool| {
            let c = [(x, y), (x + w, y), (x + w, y + w), (x, y + w), (x, y)];
            let mut members = Vec::new();
            for s in c.windows(2) {
                members.push((
                    curves.len(),
                    if cw {
                        OrientType::Opposite
                    } else {
                        OrientType::Same
                    },
                ));
                curves.push(line(s[0], s[1]));
            }
            if cw {
                members.reverse();
            }
            members
        };
        let mut cases: Vec<(&str, Case)> = Vec::new();
        // 1. an outer square with a 12 x 12 grid of separate holes, and a second set
        {
            let mut curves = Vec::new();
            let mut set = vec![square(&mut curves, 0.0, 0.0, 100.0, false)];
            for i in 0..12 {
                for j in 0..12 {
                    let (x, y) = (5.0 + 7.5 * f64::from(i), 5.0 + 7.5 * f64::from(j));
                    set.push(square(&mut curves, x, y, 3.0, true));
                }
            }
            let other = vec![
                square(&mut curves, 200.0, 0.0, 10.0, false),
                square(&mut curves, 202.0, 2.0, 2.0, true),
            ];
            cases.push(("grid", (curves, vec![set, other])));
        }
        // 2. holes touching the outer loop and each other at corners (chained joins)
        {
            let mut curves = Vec::new();
            let mut set = vec![square(&mut curves, 0.0, 0.0, 30.0, false)];
            set.push(square(&mut curves, 0.0, 0.0, 5.0, true)); // touches the outer loop
            set.push(square(&mut curves, 20.0, 20.0, 5.0, true));
            set.push(square(&mut curves, 25.0, 25.0, 5.0, true)); // touches the one before
            set.push(square(&mut curves, 10.0, 10.0, 2.0, true));
            for i in 0..40 {
                set.push(square(
                    &mut curves,
                    12.0 + 0.3 * f64::from(i),
                    2.0,
                    0.1,
                    true,
                ));
            }
            cases.push(("touching", (curves, vec![set])));
        }
        // 3. a hole whose curve does not evaluate to a finite start (when such a line can be
        //    made at all)
        let nan_line = |a: (f64, f64), b: (f64, f64)| {
            crate::primitive::api_curves::create_line_segment(
                Point3::new(a.0, a.1, 0.0),
                Point3::new(b.0, b.1, 0.0),
            )
            .ok()
            .map(Curve::from)
        };
        if let (Some(c0), Some(c1)) = (
            nan_line((f64::NAN, 1.0), (2.0, 2.0)),
            nan_line((2.0, 2.0), (f64::NAN, 1.0)),
        ) {
            let mut curves = Vec::new();
            let mut set = vec![square(&mut curves, 0.0, 0.0, 10.0, false)];
            let i = curves.len();
            curves.push(c0);
            curves.push(c1);
            set.push(vec![(i, OrientType::Same), (i + 1, OrientType::Same)]);
            set.push(square(&mut curves, 4.0, 4.0, 1.0, true));
            cases.push(("not finite", (curves, vec![set])));
        }
        for (name, (curves, sets)) in &cases {
            for tol in [1e-6, 1e-3, 0.5, 0.0, -1.0, 1e-200, f64::NAN, f64::INFINITY] {
                let mut outer: Vec<usize> = sets.iter().map(Vec::len).collect();
                let mut counts: Vec<usize> = sets.iter().flatten().map(Vec::len).collect();
                let mut ordered: Vec<usize> =
                    sets.iter().flatten().flatten().map(|m| m.0).collect();
                let mut orients: Vec<OrientType> =
                    sets.iter().flatten().flatten().map(|m| m.1).collect();
                let (mut o2, mut c2, mut d2, mut r2) = (
                    outer.clone(),
                    counts.clone(),
                    ordered.clone(),
                    orients.clone(),
                );
                let got = join_touching_loops(
                    &k,
                    curves,
                    &mut ordered,
                    &mut counts,
                    &mut orients,
                    &mut outer,
                    tol,
                );
                let want = join_touching_loops_reference(
                    &k, curves, &mut d2, &mut c2, &mut r2, &mut o2, tol,
                );
                assert_eq!(got.is_ok(), want.is_ok(), "{name} tol={tol}");
                assert_eq!(
                    (&ordered, &counts, &orients, &outer),
                    (&d2, &c2, &r2, &o2),
                    "{name} tol={tol}"
                );
            }
        }
        // the touching case does join (the test is not vacuous)
        let (curves, sets) = &cases[1].1;
        let mut outer: Vec<usize> = sets.iter().map(Vec::len).collect();
        let mut counts: Vec<usize> = sets.iter().flatten().map(Vec::len).collect();
        let mut ordered: Vec<usize> = sets.iter().flatten().flatten().map(|m| m.0).collect();
        let mut orients: Vec<OrientType> = sets.iter().flatten().flatten().map(|m| m.1).collect();
        join_touching_loops(
            &k,
            curves,
            &mut ordered,
            &mut counts,
            &mut orients,
            &mut outer,
            1e-6,
        )
        .unwrap();
        assert!(outer[0] < sets[0].len(), "{outer:?}");
    }

    #[test]
    fn first_and_second_partials_fast_match_evaluate_bit_for_bit() {
        use crate::surface::surface::p1::{evaluate_1st_derivatives, evaluate_2nd_derivatives};
        use crate::surface::torus::TorusOptions;

        let k = Kernel::default();
        let frame = Axis2Placement::default();
        let plane = Surface::from(Plane::from_normal(Point3::ZERO, Vec3::Z));
        let sphere = Surface::from(Sphere::create_canonical(&k, &frame, 2.0).unwrap());
        let torus = Surface::from(
            Torus::create_canonical(&k, &frame, 4.0, 1.5, TorusOptions::default(), None).unwrap(),
        );
        let line = Curve::from(
            Line::create_line_segment(
                3,
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(3.0, 0.0, 4.0),
                None,
            )
            .unwrap(),
        );
        let rev = Surface::from(
            SurfOfRevolution::create_canonical(&k, line, Point3::ZERO, Vec3::Z, false).unwrap(),
        );
        let bspline = match torus.kind() {
            SurfaceKind::Torus(t) => Surface::from(t.base().base().clone()),
            _ => panic!("torus kind"),
        };
        let surfaces = [
            ("plane", plane),
            ("sphere", sphere),
            ("torus", torus),
            ("rev", rev),
            ("bspline", bspline),
        ];
        for (name, s) in &surfaces {
            let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
            for &fu in &[0.1, 0.37, 0.72] {
                for &fv in &[0.15, 0.48, 0.83] {
                    let uv = dom.evaluate(fu, fv);
                    let f1 = EvaluateFlags {
                        u_side: Side::Left,
                        v_side: Side::Right,
                        only_upper_half: true,
                        non_zero_tangents: true,
                    };
                    let e1 = s.evaluate(&k, uv, 1, 1, f1).unwrap();
                    let (p, du, dv) =
                        evaluate_1st_derivatives(&k, s, uv, Side::Left, Side::Right).unwrap();
                    for (got, exp) in [(p, e1[0][0]), (du, e1[1][0]), (dv, e1[0][1])] {
                        assert_eq!(
                            [got.x.to_bits(), got.y.to_bits(), got.z.to_bits()],
                            [exp.x.to_bits(), exp.y.to_bits(), exp.z.to_bits()],
                            "{name} 1st mismatch at ({fu},{fv})"
                        );
                    }
                    let e2 = s.evaluate(&k, uv, 2, 2, f1).unwrap();
                    let d2 = evaluate_2nd_derivatives(&k, s, uv, Side::Left, Side::Right).unwrap();
                    for (got, exp) in [
                        (d2.point, e2[0][0]),
                        (d2.du, e2[1][0]),
                        (d2.dv, e2[0][1]),
                        (d2.duv, e2[1][1]),
                        (d2.duu, e2[2][0]),
                        (d2.dvv, e2[0][2]),
                    ] {
                        assert_eq!(
                            [got.x.to_bits(), got.y.to_bits(), got.z.to_bits()],
                            [exp.x.to_bits(), exp.y.to_bits(), exp.z.to_bits()],
                            "{name} 2nd mismatch at ({fu},{fv})"
                        );
                    }
                }
            }
        }
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
