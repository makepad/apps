
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::kernel::ContactReadings;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::CPoint;
    use crate::nurbs::srf_basic::Surface as NurbSurface;
    use crate::surface::sphere::Sphere;

    fn plane_z(z: f64) -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Vec3::new(-1.0, -1.0, z),
                Vec3::new(1.0, -1.0, z),
                Vec3::new(-1.0, 1.0, z),
                Vec3::new(1.0, 1.0, z),
            )
            .unwrap(),
        )
    }

    /// A unit sphere resting on the plane z = -1 touches it at its south pole only:
    /// the contact point is found, and no direction continues from it.
    #[test]
    fn sphere_on_plane_is_a_touching_point() {
        let k = Kernel::default();
        let sphere =
            Surface::from(Sphere::create_canonical(&k, &Axis2Placement::default(), 1.0).unwrap());
        let plane = plane_z(-1.0);
        let doms = [
            sphere.natural_uv_domain_with_nurb(&k).unwrap(),
            plane.natural_uv_domain_with_nurb(&k).unwrap(),
        ];
        let mut tr = TangentTracer::new([&sphere, &plane], doms, 1e-6, 2.0);
        tr.sign = -1.0;
        // near the south pole (v = -90 on the sphere) and the plane's middle
        let mut x = [10.0, -85.0, 0.5, 0.5];
        let p = tr
            .solve(
                &k,
                &mut x,
                SolveMode::Free,
                Vec3::ZERO,
                Vec3::ZERO,
                None,
                0.0,
            )
            .unwrap()
            .unwrap();
        assert!(len(p.p - Vec3::new(0.0, 0.0, -1.0)) < 1e-6, "{:?}", p.p);
        let mut dirs = Vec::new();
        assert_eq!(tr.probe(&k, &p, &mut dirs).unwrap(), 0);
    }

    /// A bilinear patch over `[cx - 1, cx + 1] x [cy - 1, cy + 1]` at height
    /// `z + slope (x - cx)`.
    fn tilted(cx: f64, cy: f64, z: f64, slope: f64) -> Surface {
        let at = |dx: f64, dy: f64| Vec3::new(cx + dx, cy + dy, z + slope * dx);
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                at(-1.0, -1.0),
                at(1.0, -1.0),
                at(-1.0, 1.0),
                at(1.0, 1.0),
            )
            .unwrap(),
        )
    }

    /// The crossing mode's probe at the middle of two patches, from the contact the free
    /// solve finds there.
    fn crossing_probe(a: &Surface, b: &Surface) -> (i32, Vec<Vec3>) {
        let k = Kernel::default();
        let doms = [
            a.natural_uv_domain_with_nurb(&k).unwrap(),
            b.natural_uv_domain_with_nurb(&k).unwrap(),
        ];
        let mut tr = TangentTracer::new([a, b], doms, 1e-6, 2.0);
        tr.tangent = false;
        let mut x = [0.5; 4];
        let p = tr
            .solve(
                &k,
                &mut x,
                SolveMode::Free,
                Vec3::ZERO,
                Vec3::ZERO,
                None,
                0.0,
            )
            .unwrap()
            .unwrap();
        let mut dirs = Vec::new();
        let n = tr.probe(&k, &p, &mut dirs).unwrap();
        (n, dirs)
    }

    /// A spline strip over `[-1, 1]^2` of the given degree in x, straight in y, its control
    /// heights over the Greville abscissae of `knots`: `z` is a function of x alone.
    fn strip(p: usize, knots: &[f64], heights: &[f64]) -> Surface {
        let net = heights
            .iter()
            .enumerate()
            .map(|(i, &z)| {
                let x =
                    knots[i + 1..=i + p].iter().sum::<f64>() / f64::from(u32::try_from(p).unwrap());
                vec![CPoint::new(x, -1.0, z, 1.0), CPoint::new(x, 1.0, z, 1.0)]
            })
            .collect();
        let nurb = NurbSurface::new(net, p, 1, knots.to_vec(), vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// The tangential mode's probe where `strip` meets the plane `z = 0` at the origin, in
    /// both orders of the pair, on a kernel reading contacts by `readings`.
    fn probes_read(strip: &Surface, readings: &ContactReadings) -> [(i32, bool); 2] {
        let mut k = Kernel::default();
        k.set_contact_readings(readings.clone());
        let plane = plane_at(0.0, 0.0);
        [
            ([strip, &plane], [0.0, 0.5, 0.0, 0.0]),
            ([&plane, strip], [0.0, 0.0, 0.0, 0.5]),
        ]
        .map(|(pair, mut x)| {
            let doms = pair.map(|s| s.natural_uv_domain_with_nurb(&k).unwrap());
            let tr = TangentTracer::new(pair, doms, 1e-6, 2.0);
            let p = tr
                .solve(
                    &k,
                    &mut x,
                    SolveMode::Free,
                    Vec3::ZERO,
                    Vec3::ZERO,
                    None,
                    0.0,
                )
                .unwrap()
                .expect("they meet at the origin");
            (
                tr.probe(&k, &p, &mut Vec::new()).unwrap(),
                tr.higher_order.get(),
            )
        })
    }

    /// [`probes_read`] by the gap's measure.
    fn probes_at_origin(strip: &Surface) -> [(i32, bool); 2] {
        probes_read(strip, &ContactReadings::default())
    }

    /// A cubic strip flat over `|x| <= w / 2`, its two ends at the heights `ends`.
    fn flat_strip(w: f64, ends: [f64; 2]) -> Surface {
        let h = w / 2.0;
        let knots = [-1.0, -1.0, -1.0, -1.0, -0.6, -h, h, 0.6, 1.0, 1.0, 1.0, 1.0];
        let [a, b] = ends;
        strip(3, &knots, &[a, a, 0.0, 0.0, 0.0, 0.0, b, b])
    }

    /// #36480: a contact one reading may get wrong can be read the other way, and the record
    /// names the readings that differ from what was measured. Where the surfaces do not part
    /// (a strip flat past the largest radius, 0.256) no contact is in doubt.
    #[test]
    fn a_contact_in_doubt_can_be_read_either_way() {
        use ContactReading::{Coincident, Measured, Touching};
        // whether the probe looked for a line past its first radius, in both orders of the pair
        const LINE: [bool; 2] = [true; 2];
        const REGION: [bool; 2] = [false; 2];
        let quartic = strip(
            4,
            &[-1.0, -1.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            &[1.0, -1.0, 1.0, -1.0, 1.0],
        );
        let read = |s: &Surface, by| {
            let readings = ContactReadings::by(by);
            let looked = probes_read(s, &readings).map(|(_, higher_order)| higher_order);
            (looked, readings.others().collect::<Vec<_>>())
        };
        for (what, s, measured, other) in [
            ("x^4", &quartic, LINE, Coincident),
            ("a strip", &flat_strip(0.1, [1.0, 1.0]), REGION, Touching),
            (
                "a crossing",
                &flat_strip(0.1, [1.0, -1.0]),
                LINE,
                Coincident,
            ),
        ] {
            assert_eq!(read(s, Measured), (measured, vec![other]), "{what}");
            assert_eq!(read(s, Coincident), (REGION, Vec::new()), "{what}");
            assert_eq!(read(s, Touching), (LINE, Vec::new()), "{what}");
        }
        let wide = flat_strip(0.6, [1.0, 1.0]);
        for by in [Measured, Coincident, Touching] {
            assert_eq!(read(&wide, by), (REGION, Vec::new()), "{by:?}");
        }
    }

    /// #36480: a cubic strip that lies in the plane for `|x| <= w / 2` (the four control
    /// heights of that span are 0) and leaves it on both sides with equal curvature
    /// coincides with it at the origin, also where that span is narrower than the probe's
    /// largest radius (0.256) or its smallest (0.004): it was read as touching along a line.
    /// One that leaves the plane upwards on one side and downwards on the other crosses it
    /// once, and is read as a line is.
    /// `z = x^4`, `z = x^6` and the rational `z = x^4 / (1 + 1000 x^2)`, whose growth falls
    /// from the fourth power to the second away from the line, do touch along the line `x = 0`
    /// (#33606): two directions.
    #[test]
    fn a_strip_flat_over_one_span_is_coincident_and_a_quartic_touches_along_a_line() {
        for (w, high) in [
            (0.3, 1.0),
            (0.1, 1.0),
            (0.031, 1.0),
            (0.02, 1.0),
            (0.008, 1.0),
            (0.002, 1.0),
            (0.1, 1e-3),
            (0.031, 1e-3),
            (0.008, 1e-3),
        ] {
            assert_eq!(
                probes_at_origin(&flat_strip(w, [high, high])),
                [(-1, false); 2],
                "w {w}, {high}"
            );
            let crossing = flat_strip(w, [high, -high]);
            let line = ContactReadings::by(ContactReading::Touching);
            assert_eq!(
                probes_at_origin(&crossing),
                probes_read(&crossing, &line),
                "w {w}, {high}, crossing"
            );
        }
        for p in [4, 6] {
            let knots = [vec![-1.0; p + 1], vec![1.0; p + 1]].concat();
            // the Bezier heights of x^p over [-1, 1], p even
            let heights: Vec<f64> = (0..=p)
                .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
                .collect();
            let line = strip(p, &knots, &heights);
            assert_eq!(probes_at_origin(&line), [(2, true); 2], "x^{p}");
        }
        // over [-1, 1] the degree 4 Bezier values of 1, x, x^2, x^3 and x^4
        let ones = [1.0; 5];
        let x1 = [-1.0, -0.5, 0.0, 0.5, 1.0];
        let x2 = [1.0, 0.0, -1.0 / 3.0, 0.0, 1.0];
        let x3 = [-1.0, 0.5, 0.0, -0.5, 1.0];
        let x4 = [1.0, -1.0, 1.0, -1.0, 1.0];
        let net = (0..5)
            .map(|i| {
                let w = ones[i] + 1000.0 * x2[i];
                let x = x1[i] + 1000.0 * x3[i];
                vec![CPoint::new(x, -w, x4[i], w), CPoint::new(x, w, x4[i], w)]
            })
            .collect();
        let knots = [vec![-1.0; 5], vec![1.0; 5]].concat();
        let nurb = NurbSurface::new(net, 4, 1, knots, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        let rational = Surface::from(BSplineSurface::from_nurb(nurb, false));
        assert_eq!(probes_at_origin(&rational), [(2, true); 2], "rational");
    }

    /// #35153: two coincident patches read as coincident at the probe's first radius, as on
    /// main. The second has a bare face owner, so its drops fail (`Unported`: the face's
    /// tolerance cannot be reached); the higher-order test's drops failing must keep main's
    /// answer, -1, not fail the probe. A cancellation is still let through.
    #[test]
    fn a_failed_drop_keeps_the_probe_coincident_but_a_cancellation_passes() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        let a = plane_z(0.0);
        let mut b = plane_z(0.0);
        b.set_owner(Some(ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(1),
        }));
        let probe = |k: &Kernel| -> Result<i32> {
            let doms = [
                a.natural_uv_domain_with_nurb(k)?,
                b.natural_uv_domain_with_nurb(k)?,
            ];
            // the drop the higher-order test makes does fail
            assert!(matches!(
                b.drop_point::<crate::surface::surface::p4::NoObject>(
                    k,
                    Vec3::ZERO,
                    &doms[1],
                    &crate::surface::surface::p5::DropPointOptions::default(),
                ),
                Err(SolidError::Unported { .. })
            ));
            let tr = TangentTracer::new([&a, &b], doms, 1e-6, 2.0);
            let mut x = [0.5; 4];
            let p = tr
                .solve(
                    k,
                    &mut x,
                    SolveMode::Free,
                    Vec3::ZERO,
                    Vec3::ZERO,
                    None,
                    0.0,
                )?
                .expect("the coincident patches meet");
            let n = tr.probe(k, &p, &mut Vec::new())?;
            // main's answer keeps the solves undamped
            assert!(!tr.higher_order.get());
            Ok(n)
        };
        assert_eq!(probe(&Kernel::default()).unwrap(), -1);
        // that drop polls no cancellation before it fails; one that does is let through
        assert!(matches!(
            unless_cancelled::<()>(Err(SolidError::cancelled("drop"))),
            Err(SolidError::Cancelled { .. })
        ));
        assert!(matches!(
            unless_cancelled::<()>(Err(SolidError::unported("drop", "test"))),
            Ok(None)
        ));
    }

    /// The plane `z = 0` over `[cx - 1, cx + 1] x [cy - 1, cy + 1]`, as a plane.
    fn plane_at(cx: f64, cy: f64) -> Surface {
        Surface::from(Plane::new(
            Vec3::new(cx, cy, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Point2::new(1.0, 1.0),
            &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
        ))
    }

    /// #18930: two parallel patches 1e-9 apart, within the tolerance 1e-6 but not
    /// meeting, give the crossing probe no direction (it took every direction, and
    /// called them coincident); a patch crossing the plane `z = 0` at 1e-3 rad along
    /// x = cx gives it the two directions of their crossing line, at the origin and 1e6
    /// from it, with the plane as a B-spline patch and as a plane.
    #[test]
    fn the_probe_continues_only_where_the_surfaces_meet() {
        let (n, dirs) = crossing_probe(&tilted(0.0, 0.0, 0.0, 0.0), &tilted(0.0, 0.0, 1e-9, 0.0));
        assert_eq!((n, dirs.len()), (0, 0), "{dirs:?}");
        for c in [0.0, 1e6] {
            for flat in [tilted(c, c, 0.0, 0.0), plane_at(c, c)] {
                let (n, dirs) = crossing_probe(&flat, &tilted(c, c, 0.0, 1e-3));
                assert_eq!(n, 2, "at {c}: {dirs:?}");
                for d in &dirs {
                    assert!(d.y.abs() > 1.0 - 1e-6, "at {c}: {dirs:?}");
                }
                assert!(dirs[0].y * dirs[1].y < 0.0, "at {c}: {dirs:?}");
            }
        }
    }

    /// A point asked for again is answered with its first evaluation, bit for bit, by the
    /// tracer and its copies, without solving the round's station again; the point one
    /// ulp beside it is evaluated.
    #[test]
    fn a_point_asked_for_again_is_not_evaluated_again() {
        let (k, round) = crate::surface::extend::test_support::round_blend(1, true);
        let round = Surface::from(round);
        let plane = plane_z(0.0);
        let doms = [
            round.natural_uv_domain_with_nurb(&k).unwrap(),
            plane.natural_uv_domain_with_nurb(&k).unwrap(),
        ];
        let tr = TangentTracer::new([&round, &plane], doms, 1e-6, 20.0);
        let mid = doms[0].evaluate(0.5, 0.5);
        let evaluations = || k.blend_counts.get().evaluations;
        let n = evaluations();
        let first = tr.eval(&k, 0, mid.x, mid.y).unwrap().unwrap();
        assert_eq!(evaluations(), n + 1);
        assert_eq!(tr.eval(&k, 0, mid.x, mid.y).unwrap(), Some(first));
        assert_eq!(tr.clone().eval(&k, 0, mid.x, mid.y).unwrap(), Some(first));
        assert_eq!(evaluations(), n + 1);
        // what the surface itself gives there
        assert_eq!(tr.evaluate(&k, 0, mid.x, mid.y).unwrap(), Some(first));
        assert_eq!(evaluations(), n + 2);
        let beside = next_up(mid.x);
        assert!(tr.eval(&k, 0, beside, mid.y).unwrap().is_some());
        assert_eq!(evaluations(), n + 3);
    }

    /// `z = (x - shear y)^2` over `[-1, 1]^2`: it touches the plane `z = 0` along the
    /// line `x = shear y`.
    fn parabolic_cylinder(shear: f64) -> Surface {
        let net = [[-1.0, 1.0], [0.0, -1.0], [1.0, 1.0]]
            .iter()
            .map(|&[x, z]| {
                vec![
                    CPoint::new(x - shear, -1.0, z, 1.0),
                    CPoint::new(x + shear, 1.0, z, 1.0),
                ]
            })
            .collect();
        let knots = |p: usize| [vec![0.0; p + 1], vec![1.0; p + 1]].concat();
        let nurb = NurbSurface::new(net, 2, 1, knots(2), knots(1)).unwrap();
        Surface::from(BSplineSurface::from_nurb(nurb, false))
    }

    /// #31011: a parabolic cylinder touches a plane along the line `x = 0`, and the plane
    /// ends at `x = 5e-7`, half the tolerance past the contact. A step of 0.05 whose
    /// tangent leans `2e-5` rad toward that edge has its predictor leave the plane's
    /// domain by 5e-7, within the tolerance: it is stepped along the contact. It was
    /// refused, the surfaces not touching on the edge itself. A march started with that
    /// tangent runs to the plane's far end, and a contact that leaves through the edge
    /// 1e-5 further on (its predictor 2.5e-3 past it) still ends on it.
    #[test]
    fn a_contact_just_inside_an_edge_is_stepped_along_it() {
        let k = Kernel::default();
        let trough = parabolic_cylinder(0.0);
        let edged = || {
            Surface::from(Plane::new(
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Point2::new(1.0, 1.0),
                &Extent2d::from_bounds(-1.0, -1.0, 5e-7, 1.0),
            ))
        };
        let plane = edged();
        let doms = [
            trough.natural_uv_domain_with_nurb(&k).unwrap(),
            plane.natural_uv_domain_with_nurb(&k).unwrap(),
        ];
        let tr = TangentTracer::new([&trough, &plane], doms, 1e-6, 2.0);
        let mut x = [0.5, 0.5, 0.0, 0.0];
        let from = tr
            .solve(
                &k,
                &mut x,
                SolveMode::Free,
                Vec3::ZERO,
                Vec3::ZERO,
                None,
                0.0,
            )
            .unwrap()
            .unwrap();
        assert!(
            from.p.x.abs() < 1e-9 && from.p.y.abs() < 1e-9,
            "{:?}",
            from.p
        );
        let t = unit(Vec3::new(2e-5, 1.0, 0.0));
        let (res, next) = tr.step(&k, &from, t, 0.05).unwrap();
        let next = next.unwrap();
        assert_eq!(res, 1, "{next:?}");
        assert!(next.p.x.abs() < 1e-9, "{:?}", next.p);
        assert!((next.p.y - 0.05).abs() < 1e-6, "{:?}", next.p);
        assert!(next.x[2] <= 5e-7, "{:?}", next.x);

        let mut pts = Vec::new();
        assert!(!tr.march(&k, &from, t, &from, &mut pts, None).unwrap());
        let last = pts.last().unwrap();
        assert!(
            (last.p.y - 1.0).abs() < 1e-6 && last.p.x.abs() < 1e-6,
            "{:?}",
            last.p
        );
        // h from h0 = 0.004 times 1.5 a step: 8 steps cover 0.197. The chord rule
        // mirrors the tangent's lean at each step, so every other step leans 2e-5 toward
        // the edge and stays within the tolerance of it only up to h = 0.075: no step
        // after the eighth is shorter than 0.05, so at most 17 more reach the end
        assert!(pts.len() <= 25, "{} points", pts.len());

        // a contact that does leave through the edge, at 0.05 rad to it, 1e-5 further
        // on, still ends on the edge
        let sheared = parabolic_cylinder(0.05);
        let tr = TangentTracer::new([&sheared, &plane], doms, 1e-6, 2.0);
        let mut x = [0.5, 0.5, 0.0, 0.0];
        let from = tr
            .solve(
                &k,
                &mut x,
                SolveMode::Plane,
                Vec3::ZERO,
                Vec3::new(0.0, 1.0, 0.0),
                None,
                0.0,
            )
            .unwrap()
            .unwrap();
        assert!(
            from.p.x.abs() < 1e-9 && from.p.y.abs() < 1e-9,
            "{:?}",
            from.p
        );
        let (res, end) = tr
            .step(&k, &from, unit(Vec3::new(0.05, 1.0, 0.0)), 0.05)
            .unwrap();
        let end = end.unwrap();
        assert_eq!(res, 2, "{end:?}");
        assert_eq!(end.x[2], 5e-7);
        assert!((end.p.y - 1e-5).abs() < 1e-7, "{:?}", end.p);
    }

    /// The parabola tangents of three points, the polyline distance and the near test.
    #[test]
    fn tangent_tangents_of_three_points() {
        let pt = |x: f64, y: f64| TcPt {
            x: [x, y, x, y],
            p: Vec3::new(x, y, 0.0),
            n: Vec3::new(0.0, 0.0, 1.0),
            n2: Vec3::new(0.0, 0.0, 1.0),
            gap: 0.0,
            ang: 0.0,
        };
        let c = [pt(0.0, 0.0), pt(1.0, 1.0), pt(2.0, 0.0)];
        let (tan, fd) = tc_tangents(&c, false).unwrap();
        assert!(len(tan[1] - Vec3::new(1.0, 0.0, 0.0)) < 1e-12);
        assert_eq!(fd.len(), 12);
        let (d, seg, _) = tc_poly_dist(Vec3::new(1.5, 0.5, 0.0), &c);
        assert!(d < 1e-12 && seg == 1);
        assert!(tc_near_poly(Vec3::new(0.5, 0.5, 0.0), &c, 1e-9));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
