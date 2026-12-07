
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::nurbs::b_spline_surface::BSplineSurface;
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
