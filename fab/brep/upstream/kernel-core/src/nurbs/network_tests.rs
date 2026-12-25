
    use super::*;
    use crate::kernel::CancelToken;
    use crate::nurbs::knots::Side;

    /// A curve given by a function of its parameter.
    struct F<G: FnMut(f64) -> Vec3>(G);
    impl<G: FnMut(f64) -> Vec3> NetCurve for F<G> {
        fn point(&mut self, t: f64) -> Option<Vec3> {
            Some((self.0)(t))
        }
    }

    fn curve<'a>(f: impl FnMut(f64) -> Vec3 + 'a) -> NetworkCurve<'a> {
        NetworkCurve {
            curve: Box::new(F(f)),
            condition: None,
        }
    }

    fn lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
        a + (b - a) * t
    }

    fn line<'a>(a: Vec3, b: Vec3) -> NetworkCurve<'a> {
        curve(move |t| lerp(a, b, t))
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn u_id(index: usize) -> CurveId {
        CurveId {
            family: Family::U,
            index,
        }
    }

    fn v_id(index: usize) -> CurveId {
        CurveId {
            family: Family::V,
            index,
        }
    }

    const TOL: Tolerances = Tolerances {
        cross: 1e-3,
        fit: 1e-5,
    };

    fn built(u: Vec<NetworkCurve>, vs: Vec<NetworkCurve>) -> Surface {
        let s = network_surface(&Kernel::default(), u, vs, TOL)
            .unwrap()
            .unwrap();
        s.nurb.as_ref().unwrap().clone()
    }

    fn refused(u: Vec<NetworkCurve>, vs: Vec<NetworkCurve>) -> NetworkSurfaceRefusal {
        network_surface(&Kernel::default(), u, vs, TOL)
            .unwrap()
            .unwrap_err()
    }

    fn eval(s: &Surface, u: f64, w: f64) -> Vec3 {
        s.eval(u, w, Side::Left, Side::Left).unwrap()
    }

    fn domain(s: &Surface) -> ([f64; 2], [f64; 2]) {
        let r = s.parameter_bounds();
        ([r.ul, r.ur], [r.vb, r.vt])
    }

    fn grid(s: &Surface, n: usize) -> Vec<Vec3> {
        let (du, dv) = domain(s);
        let mut out = Vec::new();
        for i in 0..=n {
            for j in 0..=n {
                let (a, b) = (
                    du[0] + (du[1] - du[0]) * i as f64 / n as f64,
                    dv[0] + (dv[1] - dv[0]) * j as f64 / n as f64,
                );
                out.push(eval(s, a, b));
            }
        }
        out
    }

    /// Distance from `p` to the polyline of `f` sampled finely.
    fn dist_to(p: Vec3, f: &dyn Fn(f64) -> Vec3) -> f64 {
        (0..2000)
            .map(|k| dist_to_segment(p, f(f64::from(k) / 2000.0), f(f64::from(k + 1) / 2000.0)))
            .fold(f64::INFINITY, f64::min)
    }

    /// The bilinearly blended Coons patch of four straight lines reproduces the hyperbolic
    /// paraboloid z = x·y they bound, exactly; four coplanar curves (two arcs, two lines) give a
    /// patch in their plane.
    #[test]
    fn coons_patch_reproduces_a_hyperbolic_paraboloid_and_a_plane() {
        let p = |x: f64, y: f64| v(x, y, x * y);
        let s = built(
            vec![
                line(p(0.0, 0.0), p(4.0, 0.0)),
                line(p(0.0, 3.0), p(4.0, 3.0)),
            ],
            vec![
                line(p(0.0, 0.0), p(0.0, 3.0)),
                line(p(4.0, 3.0), p(4.0, 0.0)),
            ],
        );
        for q in grid(&s, 20) {
            assert!(
                (q.z - q.x * q.y).abs() < 1e-9,
                "{q:?} off z = xy by {}",
                q.z - q.x * q.y
            );
        }
        assert!(
            eval(&s, 0.5, 0.5).distance(p(2.0, 1.5)) < 1e-9,
            "the middle of the patch"
        );
        // A plane z = 0.3x + 0.2y + 1 bounded by two arcs bulging out and two lines.
        let on = |x: f64, y: f64| v(x, y, 0.3 * x + 0.2 * y + 1.0);
        let arc = |y: f64, sign: f64| {
            move |t: f64| {
                on(
                    10.0 * t,
                    y + sign * 2.0 * det::sin(std::f64::consts::PI * t),
                )
            }
        };
        let s = built(
            vec![curve(arc(0.0, -1.0)), curve(arc(8.0, 1.0))],
            vec![
                line(on(0.0, 0.0), on(0.0, 8.0)),
                line(on(10.0, 0.0), on(10.0, 8.0)),
            ],
        );
        for q in grid(&s, 20) {
            assert!(
                (q.z - (0.3 * q.x + 0.2 * q.y + 1.0)).abs() < 1e-9,
                "{q:?} off the plane"
            );
        }
    }

    /// #29082: a network takes up to [`MAX_NETWORK_CURVES`] (64) curves in one direction. Sixty-four
    /// sections of the smooth surface z = 0.05x² − 0.03y² + 0.02xy, between two of its v-curves,
    /// build a surface that follows it; a 65th section is refused as too many.
    #[test]
    fn sixty_four_sections_one_way_build_and_a_65th_is_refused() {
        let z = |x: f64, y: f64| 0.05 * x * x - 0.03 * y * y + 0.02 * x * y;
        let ucurve = |y: f64| move |t: f64| v(10.0 * t, y, z(10.0 * t, y));
        let vcurve = |x: f64| move |t: f64| v(x, 8.0 * t, z(x, 8.0 * t));
        let sections = |n: usize| {
            (0..n)
                .map(|j| curve(ucurve(8.0 * j as f64 / (n - 1) as f64)))
                .collect::<Vec<_>>()
        };
        let sides = || vec![curve(vcurve(10.0)), curve(vcurve(0.0))];
        assert_eq!(MAX_NETWORK_CURVES, 64);
        let s = built(sections(64), sides());
        let worst = grid(&s, 20)
            .into_iter()
            .map(|q| (q.z - z(q.x, q.y)).abs())
            .fold(0.0, f64::max);
        assert!(worst < 1e-4, "the surface leaves z(x, y) by {worst}");
        assert!(matches!(
            refused(sections(65), sides()),
            NetworkSurfaceRefusal::TooManyCurves
        ));
    }

    /// Area of a surface over its whole domain: `|S_u × S_v|` by central differences on an n × n grid
    /// of cell centres.
    fn area(s: &Surface, n: usize) -> f64 {
        let (du, dv) = domain(s);
        let (hu, hv) = ((du[1] - du[0]) / n as f64, (dv[1] - dv[0]) / n as f64);
        let mut a = 0.0;
        for i in 0..n {
            for j in 0..n {
                let (x, y) = (du[0] + hu * (i as f64 + 0.5), dv[0] + hv * (j as f64 + 0.5));
                let su = (eval(s, x + hu * 0.25, y) - eval(s, x - hu * 0.25, y)) / (hu * 0.5);
                let sv = (eval(s, x, y + hv * 0.25) - eval(s, x, y - hv * 0.25)) / (hv * 0.5);
                a += su.cross(sv).length() * hu * hv;
            }
        }
        a
    }

    /// A ring of radius `r` at height `z` about the z-axis, from angle `a0`, turning `turn`
    /// (+1 counter-clockwise, -1 clockwise) once round.
    fn ring<'a>(r: f64, z: f64, a0: f64, turn: f64) -> NetworkCurve<'a> {
        curve(move |t| {
            let a = a0 + turn * std::f64::consts::TAU * t;
            v(r * det::cos(a), r * det::sin(a), z)
        })
    }

    /// The straight lines from the ring of radius `r0` at 0 to the one of `r1` at `h`, at the
    /// angles `deg` (degrees).
    fn generators<'a>(r0: f64, r1: f64, h: f64, deg: &[f64]) -> Vec<NetworkCurve<'a>> {
        deg.iter()
            .map(|d| {
                let a = d.to_radians();
                line(
                    v(r0 * det::cos(a), r0 * det::sin(a), 0.0),
                    v(r1 * det::cos(a), r1 * det::sin(a), h),
                )
            })
            .collect()
    }

    /// The surface's distance from the frustum (cone, or cylinder for `r0 = r1`) between the
    /// rings of radius `r0` at 0 and `r1` at `h` about the z-axis, worst on a 64 × 64 grid: at
    /// height `z` the frustum's radius is `r0 + (r1 − r0) z / h`, and a point's distance from
    /// it is at most its radial miss there (exact for the cylinder; the cone's slant only
    /// shortens it by the cosine of its half-angle), and its height must stay within `[0, h]`.
    fn off_frustum(s: &Surface, r0: f64, r1: f64, h: f64) -> f64 {
        let mut worst = 0.0f64;
        for p in grid(s, 64) {
            let want = r0 + (r1 - r0) * p.z / h;
            worst = worst.max((det::hypot(p.x, p.y) - want).abs());
            worst = worst.max((-p.z).max(p.z - h).max(0.0));
        }
        worst
    }

    /// The surface closes on itself across its seam in u: its first and last columns are one
    /// curve, and its first and second u-derivatives agree there (a periodic C2 cubic), at
    /// eleven heights. The seam rows equal the end values to rounding: an LU solve of a system
    /// of a few hundred unknowns, its entries the basis values (at most 1), off by a few
    /// hundred ulps of the derivative's size, far below 1e-9 of it.
    fn closes_round_in_u(s: &Surface) {
        let (du, dv) = domain(s);
        for k in 0..=10 {
            let w = dv[0] + (dv[1] - dv[0]) * f64::from(k) / 10.0;
            let at =
                |u: f64, upper: bool| s.derivs(u, w, Side::Left, Side::Left, upper, 2, 0).unwrap();
            let (a, b) = (at(du[0], false), at(du[1], true));
            for order in 0..=2 {
                let (x, y) = (a[order][0], b[order][0]);
                let scale = 1.0 + x.length();
                assert!(
                    x.distance(y) <= 1e-9 * scale,
                    "order {order} at v = {w}: {x:?} against {y:?}"
                );
            }
        }
    }

    /// The issue's tube (#34061): rings of radius 10 at z = 0 and z = 20 and four straight lines
    /// on the cylinder joining them at 0°, 90°, 180° and 270°. Every curve lies on the cylinder,
    /// and the lines are linear in v as the two-ring skin is, so the Gordon surface is the skin
    /// of the two rings: the cylinder itself, to the fit (1e-5 here). Its area is the lateral
    /// area 2π r h = 2π · 10 · 20 = 1256.637 mm²: the rings are read by arc length from seams on
    /// the first line, so the parametrisation's speed is constant and the midpoint rule of
    /// [`area`] is exact but for the fit, which moves the radius, and the area with it, by a
    /// relative 1e-6 at most. The seam closes with the surface's slope and curvature, so the
    /// curvature does not jump across any curve of the network: every one is on simple knots
    /// of the cubic in u, and the seam's knot is one of them. The first line is the seam
    /// whichever of the rings' points it crosses, here each ring's own start at 0°.
    #[test]
    fn rings_and_lines_on_a_cylinder_build_the_cylinder_closed_round() {
        let s = built(
            vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, 0.0, 1.0)],
            generators(10.0, 10.0, 20.0, &[0.0, 90.0, 180.0, 270.0]),
        );
        assert!(off_frustum(&s, 10.0, 10.0, 20.0) < 2e-5);
        let want = std::f64::consts::TAU * 10.0 * 20.0;
        assert!(
            (area(&s, 128) - want).abs() < 1e-4 * want,
            "{}",
            area(&s, 128)
        );
        closes_round_in_u(&s);
        // the seam on the first line, at 90°, wherever the rings start (here at 45° and -100°,
        // the second running clockwise): the same cylinder
        let s = built(
            vec![ring(10.0, 0.0, 0.785, 1.0), ring(10.0, 20.0, -1.745, -1.0)],
            generators(10.0, 10.0, 20.0, &[90.0, 0.0, 180.0, 270.0]),
        );
        assert!(off_frustum(&s, 10.0, 10.0, 20.0) < 2e-5);
        assert!((eval(&s, domain(&s).0[0], 0.5) - v(0.0, 10.0, 10.0)).length() < 2e-5);
        closes_round_in_u(&s);
    }

    /// The sides are the curves the network placed there, not the first and last given. Rings
    /// of radius 10 at z = 0, 20 and 10 (given out of order) with lines across at 0°, 90°, 180°
    /// and 270°: the tube runs from the first ring given to the second (the third lies inside,
    /// at z = 10), its seam the first line. The same lines given as the u-curves, with the rings
    /// across: the rings are put in u, so the ends are the same rings, named in their own
    /// family. An open Coons patch keeps its order: its sides are its four curves. A loft of
    /// rings names no curve across. Two lines with one line across: across their ends (x = 0),
    /// it is a side; partway (x = 4), it lies inside, and no curve across is a side.
    #[test]
    fn the_sides_are_the_curves_placed_there() {
        let sides = |u: Vec<NetworkCurve>, vs: Vec<NetworkCurve>| {
            network_surface_with_sides(&Kernel::default(), u, vs, TOL)
                .unwrap()
                .unwrap()
                .1
        };
        let rings = || {
            vec![
                ring(10.0, 0.0, 0.0, 1.0),
                ring(10.0, 20.0, 0.0, 1.0),
                ring(10.0, 10.0, 0.0, 1.0),
            ]
        };
        let lines = || generators(10.0, 10.0, 20.0, &[0.0, 90.0, 180.0, 270.0]);
        assert_eq!(
            sides(rings(), lines()),
            NetworkSides {
                closed: true,
                u_ends: [u_id(0), u_id(1)],
                v_ends: Some([v_id(0), v_id(0)]),
            }
        );
        assert_eq!(
            sides(lines(), rings()),
            NetworkSides {
                closed: true,
                u_ends: [v_id(0), v_id(1)],
                v_ends: Some([u_id(0), u_id(0)]),
            }
        );
        let open = sides(
            vec![
                line(v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)),
                line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
            ],
            vec![
                line(v(0.0, 0.0, 0.0), v(0.0, 10.0, 0.0)),
                line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0)),
            ],
        );
        assert_eq!(
            open,
            NetworkSides {
                closed: false,
                u_ends: [u_id(0), u_id(1)],
                v_ends: Some([v_id(0), v_id(1)]),
            }
        );
        for (x, v_ends) in [(0.0, Some([v_id(0), v_id(0)])), (4.0, None)] {
            let one = sides(
                vec![
                    line(v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0)),
                    line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
                ],
                vec![line(v(x, 0.0, 0.0), v(x, 10.0, 0.0))],
            );
            assert_eq!(
                one,
                NetworkSides {
                    closed: false,
                    u_ends: [u_id(0), u_id(1)],
                    v_ends,
                },
                "across at x = {x}"
            );
        }
        let loft = sides(
            vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, 0.0, 1.0)],
            vec![],
        );
        assert_eq!(
            loft,
            NetworkSides {
                closed: true,
                u_ends: [u_id(0), u_id(1)],
                v_ends: None,
            }
        );
    }

    /// A ring of radius `r` at height `z` read with joints at its quarter points, as a sketch
    /// circle is (its spans end there, `sources::CurveChain`), from angle 0 counter-clockwise.
    struct QuarterRing(f64, f64);
    impl NetCurve for QuarterRing {
        fn point(&mut self, t: f64) -> Option<Vec3> {
            let a = std::f64::consts::TAU * t;
            Some(v(self.0 * det::cos(a), self.0 * det::sin(a), self.1))
        }
        fn joints(&self) -> Vec<f64> {
            vec![0.25, 0.5, 0.75]
        }
    }
    fn quarter_ring<'a>(r: f64, z: f64) -> NetworkCurve<'a> {
        NetworkCurve {
            curve: Box::new(QuarterRing(r, z)),
            condition: None,
        }
    }

    /// #34061, at the app's tolerances (crossings 0.01, fit 1e-4): rings whose joints are at
    /// their quarter points, with lines crossing them there (0°, 90°, 180°, 270°: the issue's
    /// tube, its rings sketch circles), and a loft of two plain rings, whose second seam is found
    /// as the point nearest the first's. Each seam or crossing is located to a few 1e-9 of the
    /// ring, so a joint at it, or the second ring's start, came out a second break that close
    /// beside it and no interpolation solved the fitting space ("solidcore failed (status
    /// 1001)"). Both are the cylinder r = 10, h = 20, to the fit, of area 2π · 10 · 20 (the
    /// midpoint rule exact as in `rings_and_lines_on_a_cylinder_build_the_cylinder_closed_round`).
    #[test]
    fn rings_with_joints_at_crossings_and_a_plain_loft_build_at_the_app_tolerances() {
        let app = Tolerances {
            cross: 0.01,
            fit: 1e-4,
        };
        let want = std::f64::consts::TAU * 10.0 * 20.0;
        let build = |u: Vec<NetworkCurve>, vs: Vec<NetworkCurve>| {
            let s = network_surface(&Kernel::default(), u, vs, app)
                .unwrap()
                .unwrap();
            s.nurb.as_ref().unwrap().clone()
        };
        for s in [
            build(
                vec![quarter_ring(10.0, 0.0), quarter_ring(10.0, 20.0)],
                generators(10.0, 10.0, 20.0, &[0.0, 90.0, 180.0, 270.0]),
            ),
            build(
                vec![quarter_ring(10.0, 0.0), quarter_ring(10.0, 20.0)],
                Vec::new(),
            ),
            build(
                vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, 0.0, 1.0)],
                Vec::new(),
            ),
        ] {
            assert!(off_frustum(&s, 10.0, 10.0, 20.0) < 2e-4);
            assert!(
                (area(&s, 128) - want).abs() < 1e-4 * want,
                "{}",
                area(&s, 128)
            );
            closes_round_in_u(&s);
        }
    }

    /// tangency-labs/solidcraft#35147 review: a loft of two rings with joints at their quarter
    /// points, at the app's tolerances, from a radius of 10 to 5000, 20 and twice the radius
    /// apart. The second's seam is the point nearest the first's, read to a few 1e-9 of the ring,
    /// so its quarter points came out that far from the first's: breaks closer than the surface
    /// tells knots apart (1.2e-8), which the surface then moved. Each quarter point is one break
    /// now, so every knot comes from halving the quarters. A circle is as easy to fit everywhere
    /// but beside its joints, where the map from arc length to its parameter bends a little (its
    /// table measures chords, its end slope the true speed): equal spans up to 1250, 1/128 each,
    /// and a few spans halved to 1/512 at 2000 and 1/1024 at 5000 beside each quarter point.
    /// None is halved past 1/2048. The surface is the cylinder to the fit.
    #[test]
    fn a_loft_of_rings_has_one_break_at_each_quarter_at_every_size() {
        let app = Tolerances {
            cross: 0.01,
            fit: 1e-4,
        };
        for r in [10.0, 900.0, 1000.0, 1250.0, 2000.0, 5000.0] {
            for h in [20.0, 2.0 * r] {
                let s = network_surface(
                    &Kernel::default(),
                    vec![quarter_ring(r, 0.0), quarter_ring(r, h)],
                    Vec::new(),
                    app,
                )
                .unwrap()
                .unwrap_or_else(|e| panic!("r {r}, h {h}: {e:?}"));
                let s = s.nurb.as_ref().unwrap().clone();
                let nearest = s
                    .u_knots()
                    .windows(2)
                    .map(|w| w[1] - w[0])
                    .filter(|d| *d > 0.0)
                    .fold(f64::INFINITY, f64::min);
                assert!(nearest > 0.999 / 2048.0, "r {r}, h {h}: {nearest:e}");
                let off = off_frustum(&s, r, r, h);
                assert!(off < 2e-4, "r {r}, h {h}: {off:e}");
                closes_round_in_u(&s);
            }
        }
    }

    /// tangency-labs/solidcraft#35147 review: rings whose starts are a hair apart, at the app's
    /// tolerances. The first starts at 0°, the second `d` mm of arc round from it either way,
    /// with a line across at 0° alone and four at 0°, 90°, 180° and 270°. The 0° line crosses
    /// the second ring once, `d` from its start, though points at both of the ring's ends are
    /// within the 0.01 mm of it (for `d` up to that): it was refused as crossing it twice. Each
    /// is the cylinder r = 10, h = 20, closed round, to the fit.
    #[test]
    fn a_line_crossing_a_ring_a_hair_from_its_start_crosses_it_once() {
        let app = Tolerances {
            cross: 0.01,
            fit: 1e-4,
        };
        for across in [&[0.0][..], &[0.0, 90.0, 180.0, 270.0][..]] {
            for d in [1e-9, 1e-7, 3e-5, 9e-5, 1e-4, 6e-4, 6e-3, 1e-2, 0.1] {
                for d in [d, -d] {
                    let s = network_surface(
                        &Kernel::default(),
                        vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, d / 10.0, 1.0)],
                        generators(10.0, 10.0, 20.0, across),
                        app,
                    )
                    .unwrap()
                    .unwrap_or_else(|e| panic!("{} across, {d:e}: {e:?}", across.len()));
                    let s = s.nurb.as_ref().unwrap().clone();
                    let off = off_frustum(&s, 10.0, 10.0, 20.0);
                    assert!(off < 2e-4, "{} across, {d:e}: {off:e}", across.len());
                    closes_round_in_u(&s);
                }
            }
        }
    }

    /// A frustum: rings of radius 10 at z = 0 and 5 at z = 20, and lines between them at 0°,
    /// 120° and 240°, given as the u-curves with the rings across (the rings are put in u). The
    /// skin of two rings read by arc length from aligned seams joins points at equal angles by
    /// straight lines, which are the cone's generators, and the given lines are three of them,
    /// so the surface is the frustum. Its lateral area is π (r0 + r1) √((r0 − r1)² + h²) =
    /// 15π √425 = 971.47 mm²; the midpoint rule is exact on it too (the speed across is
    /// constant and along a ring linear in v, so `|S_u × S_v|` is linear in v).
    #[test]
    fn rings_given_across_lines_on_a_cone_build_the_frustum() {
        let s = built(
            generators(10.0, 5.0, 20.0, &[0.0, 120.0, 240.0]),
            vec![ring(10.0, 0.0, 0.0, 1.0), ring(5.0, 20.0, 0.0, 1.0)],
        );
        assert!(off_frustum(&s, 10.0, 5.0, 20.0) < 2e-5);
        let want = std::f64::consts::PI * 15.0 * 425f64.sqrt();
        assert!(
            (area(&s, 128) - want).abs() < 1e-4 * want,
            "{}",
            area(&s, 128)
        );
        closes_round_in_u(&s);
    }

    /// Rings alone, a closed loft: the second ring starts 1 rad round from the first and runs
    /// the other way. Its seam is the point nearest the first ring's start, and it is turned to
    /// run the first ring's way, so the two are read from the same angle the same way round and
    /// the loft is the cylinder, of area 2π · 10 · 20 as above. Two rings with one line across
    /// take the line as their seam, the second ring turned to run the first's way.
    #[test]
    fn a_loft_of_rings_is_the_cylinder_closed_round() {
        let s = built(
            vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, 1.0, -1.0)],
            vec![],
        );
        assert!(off_frustum(&s, 10.0, 10.0, 20.0) < 2e-5);
        let want = std::f64::consts::TAU * 10.0 * 20.0;
        assert!(
            (area(&s, 128) - want).abs() < 1e-4 * want,
            "{}",
            area(&s, 128)
        );
        closes_round_in_u(&s);
        let s = built(
            vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, 0.0, -1.0)],
            generators(10.0, 10.0, 20.0, &[30.0]),
        );
        assert!(off_frustum(&s, 10.0, 10.0, 20.0) < 2e-5);
        closes_round_in_u(&s);
    }

    /// A ring and a point: a cone, the point its apex (a ring of no size, the side it stands
    /// for collapsed). Radius 10 at z = 0, apex at z = 10, four generators: its lateral area is
    /// π r √(r² + h²) = 10π √200 = 444.29 mm²; the points of the surface lie on the cone.
    #[test]
    fn a_ring_and_its_apex_build_a_cone() {
        let s = built(
            vec![ring(10.0, 0.0, 0.0, 1.0), apex(v(0.0, 0.0, 10.0))],
            generators(10.0, 0.0, 10.0, &[0.0, 90.0, 180.0, 270.0]),
        );
        assert!(off_frustum(&s, 10.0, 0.0, 10.0) < 2e-5);
        let want = std::f64::consts::PI * 10.0 * 200f64.sqrt();
        assert!(
            (area(&s, 128) - want).abs() < 1e-4 * want,
            "{}",
            area(&s, 128)
        );
        closes_round_in_u(&s);
    }

    /// What a closed network does not build: closed curves both ways (a torus's network), a
    /// ring and an open curve in one direction, a condition on a ring, and one on a curve
    /// across a tube (it lies inside the network).
    #[test]
    fn closed_networks_that_are_not_built_are_refused_by_name() {
        // a meridian of the torus whose tube is centred on the circle of radius 11 in z = 0:
        // it crosses both rings, of radius 10 and 12, in that plane
        let meridian = curve(|t| {
            let a = std::f64::consts::TAU * t;
            v(11.0 + det::cos(a), 0.0, det::sin(a))
        });
        assert_eq!(
            refused(
                vec![ring(10.0, 0.0, 0.0, 1.0), ring(12.0, 0.0, 0.0, 1.0)],
                vec![meridian]
            ),
            NetworkSurfaceRefusal::ClosedBothWays {
                u: u_id(0),
                v: v_id(0)
            }
        );
        assert_eq!(
            refused(
                vec![
                    ring(10.0, 0.0, 0.0, 1.0),
                    line(v(10.0, 0.0, 20.0), v(0.0, 10.0, 20.0))
                ],
                vec![]
            ),
            NetworkSurfaceRefusal::ClosedAndOpen {
                closed: u_id(0),
                open: u_id(1)
            }
        );
        let g1_ring = NetworkCurve {
            curve: Box::new(F(|t: f64| {
                let a = std::f64::consts::TAU * t;
                v(10.0 * det::cos(a), 10.0 * det::sin(a), 0.0)
            })),
            condition: Some(Condition::new(Continuity::G1, Box::new(Plane))),
        };
        assert_eq!(
            refused(vec![g1_ring, ring(10.0, 20.0, 0.0, 1.0)], vec![]),
            NetworkSurfaceRefusal::ClosedConditioned { curve: u_id(0) }
        );
        let mut across = generators(10.0, 10.0, 20.0, &[0.0, 180.0]);
        across[1].condition = Some(Condition::new(Continuity::G1, Box::new(Plane)));
        assert_eq!(
            refused(
                vec![ring(10.0, 0.0, 0.0, 1.0), ring(10.0, 20.0, 0.0, 1.0)],
                across
            ),
            NetworkSurfaceRefusal::ConditionInside { curve: v_id(1) }
        );
    }

    fn apex<'a>(p: Vec3) -> NetworkCurve<'a> {
        NetworkCurve {
            curve: Box::new(PointCurve(p)),
            condition: None,
        }
    }

    /// Three sides: one of them a point. A triangle of lines and a quarter disc (two radii and the
    /// arc, the apex at the centre) are filled flat, the whole patch on their plane, every point of
    /// the collapsed side at the apex, with the area of the triangle and of the quarter disc.
    #[test]
    fn three_sides_collapse_one_to_a_point() {
        let (a, b, c) = (v(0.0, 0.0, 2.0), v(10.0, 0.0, 2.0), v(4.0, 8.0, 2.0));
        let s = built(vec![line(a, b), apex(c)], vec![line(a, c), line(c, b)]);
        for q in grid(&s, 20) {
            assert!((q.z - 2.0).abs() < 1e-9, "{q:?} off the plane");
        }
        let (du, dv) = domain(&s);
        let collapsed = [
            eval(&s, du[0], dv[0]),
            eval(&s, du[1], dv[0]),
            eval(&s, du[0], dv[1]),
            eval(&s, du[1], dv[1]),
        ];
        assert!(
            collapsed.iter().filter(|p| p.distance(c) < 1e-12).count() == 2,
            "two corners at the apex: {collapsed:?}"
        );
        let tri = area(&s, 200);
        assert!((tri - 40.0).abs() < 1e-3, "triangle area {tri}");
        // The quarter disc of radius 10 about the origin.
        let r = 10.0;
        let arc = move |t: f64| {
            v(
                r * det::cos(std::f64::consts::FRAC_PI_2 * t),
                r * det::sin(std::f64::consts::FRAC_PI_2 * t),
                0.0,
            )
        };
        let s = built(
            vec![curve(arc), apex(Vec3::ZERO)],
            vec![
                line(Vec3::ZERO, v(r, 0.0, 0.0)),
                line(v(0.0, r, 0.0), Vec3::ZERO),
            ],
        );
        for q in grid(&s, 20) {
            assert!(
                q.z.abs() < 1e-9 && q.length() <= r + 1e-4,
                "{q:?} off the quarter disc"
            );
        }
        let quarter = area(&s, 200);
        let want = std::f64::consts::PI * r * r / 4.0;
        assert!(
            (quarter - want).abs() < 2e-3 * want,
            "quarter disc area {quarter} vs {want}"
        );
        // A point given as a v-curve is the same patch.
        let s2 = built(
            vec![
                line(Vec3::ZERO, v(r, 0.0, 0.0)),
                line(v(0.0, r, 0.0), Vec3::ZERO),
            ],
            vec![curve(arc), apex(Vec3::ZERO)],
        );
        assert!((area(&s2, 200) - quarter).abs() < 1e-6);
    }

    /// Points where a patch has no side for them, a point that moves, and a point with a
    /// continuity condition are refused, never a panic.
    #[test]
    fn misplaced_points_are_refused() {
        struct Moving;
        impl NetCurve for Moving {
            fn point(&mut self, t: f64) -> Option<Vec3> {
                Some(Vec3::new(t, 0.0, 0.0))
            }
            fn is_point(&self) -> bool {
                true
            }
        }
        let (a, b, c) = (Vec3::ZERO, v(10.0, 0.0, 0.0), v(4.0, 8.0, 0.0));
        assert_eq!(
            refused(vec![apex(a), apex(c)], vec![]),
            NetworkSurfaceRefusal::PointMisplaced
        );
        assert_eq!(
            refused(vec![line(a, b), apex(c)], vec![apex(a), line(c, b)]),
            NetworkSurfaceRefusal::PointMisplaced
        );
        assert!(!matches!(
            network_surface(
                &Kernel::default(),
                vec![apex(c)],
                vec![line(a, c), line(c, b)],
                TOL
            ),
            Ok(Ok(_))
        ));
        assert_eq!(
            refused(vec![line(a, b), apex(c)], vec![line(a, c)]),
            NetworkSurfaceRefusal::PointMisplaced
        );
        // A point between two curves of its direction.
        let mid = refused(
            vec![
                line(a, b),
                apex(v(5.0, 4.0, 0.0)),
                line(v(0.0, 8.0, 0.0), v(10.0, 8.0, 0.0)),
            ],
            vec![],
        );
        assert_eq!(mid, NetworkSurfaceRefusal::PointInside { curve: u_id(1) });
        let moving = NetworkCurve {
            curve: Box::new(Moving),
            condition: None,
        };
        assert_eq!(
            refused(vec![line(a, b), moving], vec![]),
            NetworkSurfaceRefusal::PointMoves { curve: u_id(1) }
        );
        let with_g1 = NetworkCurve {
            curve: Box::new(PointCurve(c)),
            condition: Some(Condition::new(Continuity::G1, Box::new(Plane))),
        };
        assert_eq!(
            refused(vec![line(a, b), with_g1], vec![]),
            NetworkSurfaceRefusal::PointConditioned { curve: u_id(1) }
        );
    }

    /// Two curves loft straight between them; three or more pass smoothly through all; curves
    /// given running opposite ways are turned to agree.
    #[test]
    fn curves_one_way_are_lofted() {
        let ruled = built(
            vec![
                line(Vec3::ZERO, v(10.0, 0.0, 0.0)),
                line(v(10.0, 5.0, 2.0), v(0.0, 5.0, 2.0)),
            ],
            vec![],
        );
        assert_eq!(ruled.degrees().1, 1, "ruled between two curves");
        for q in grid(&ruled, 10) {
            assert!(
                (q.z - 0.4 * q.y).abs() < 1e-9,
                "{q:?}: a flat strip, not twisted"
            );
        }
        let arc = |z: f64, r: f64| {
            move |t: f64| {
                v(
                    r * det::cos(std::f64::consts::PI * t),
                    r * det::sin(std::f64::consts::PI * t),
                    z,
                )
            }
        };
        let fs: Vec<(f64, f64)> = vec![(0.0, 5.0), (4.0, 6.0), (8.0, 5.5), (12.0, 7.0)];
        let s = built(fs.iter().map(|&(z, r)| curve(arc(z, r))).collect(), vec![]);
        // Every section lies on the surface: its iso-curve at the section's parameter is close.
        let pts = grid(&s, 60);
        for &(z, r) in &fs {
            let f = arc(z, r);
            for k in 0..=10 {
                let p = f(f64::from(k) / 10.0);
                let d = pts
                    .iter()
                    .map(|q| q.distance(p))
                    .fold(f64::INFINITY, f64::min);
                assert!(
                    d < 0.3,
                    "section at z = {z} is {d} from the surface's samples"
                );
            }
        }
    }

    /// Three curves of one direction that meet end to end (an arc, and two lines up from its ends
    /// to a common top) are the sides of a patch: a loft through them in turn folded out far past
    /// them (#17220), so it is refused, naming the two that meet. Two of them that share a corner
    /// loft to a surface inside the curves' bounding box.
    #[test]
    fn curves_one_way_that_meet_end_to_end_are_refused_not_folded() {
        let (a, b, c) = (v(30.0, 0.0, 0.0), v(0.0, 30.0, 0.0), v(30.0, 15.0, 50.0));
        let arc = |t: f64| {
            v(
                30.0 * det::cos(std::f64::consts::FRAC_PI_2 * t),
                30.0 * det::sin(std::f64::consts::FRAC_PI_2 * t),
                0.0,
            )
        };
        assert_eq!(
            refused(vec![curve(arc), line(a, c), line(b, c)], vec![]),
            NetworkSurfaceRefusal::MeetAtEnd {
                a: u_id(0),
                b: u_id(1)
            }
        );
        let s = built(vec![curve(arc), line(a, c)], vec![]);
        // The box of the arc and the line: x and y 0 to 30, z 0 to 50.
        let inside = |q: Vec3| {
            let m = TOL.cross;
            (-m..=30.0 + m).contains(&q.x)
                && (-m..=30.0 + m).contains(&q.y)
                && (-m..=50.0 + m).contains(&q.z)
        };
        let pts = grid(&s, 40);
        for q in &pts {
            assert!(inside(*q), "{q:?} outside the curves' bounding box");
        }
        // It spans to the side across: the top and the arc's far end are on it.
        for p in [b, c] {
            assert!(
                pts.iter().any(|q| q.distance(p) < TOL.cross),
                "{p:?} not on the surface"
            );
        }
    }

    /// Two straight lines one way that end in one point, `(0, -30, 0)`, the second's end
    /// computed apart and stored one unit in the last place of 140 (2.8e-14) away in every
    /// coordinate (`x` and `z` are 0 there): the sides of a flat triangle with corners
    /// `(-90, -80, 140)` and `(90, -80, 140)`. The loft has three sides, and the side where
    /// the lines meet is the first line's end, stored once: every control point of that side
    /// of the net is that point bit for bit, so the net has a pole there and not a side
    /// 2.8e-14 long pointing where the rounding left it. The far side still runs between the
    /// lines' own starts, and the surface is the triangle's plane, whose offset is a plane at
    /// any distance (`det(I - d W) = 1`): certified regular (solidcraft#24714: stored twice,
    /// the corner made the offset "not proved regular").
    #[test]
    fn curves_one_way_that_end_in_one_point_loft_to_a_side_that_is_that_point() {
        use crate::offset::construction::sheets::{certify_regular, Regularity};
        let (a, b, top) = (
            v(-90.0, -80.0, 140.0),
            v(90.0, -80.0, 140.0),
            v(0.0, -30.0, 0.0),
        );
        let e = 140.0_f64.next_up() - 140.0;
        let apart = v(e, -30.0 - e, e);
        assert!(top.distance(apart) > 0.0 && top.distance(apart) < 1.0e-13);
        let s = built(vec![line(a, top), line(b, apart)], vec![]);
        let (n, m) = (s.n(), s.m());
        let at = |i: usize, j: usize| {
            let c = s.cpt(i, j).unwrap();
            (c.x, c.y, c.z)
        };
        // the net's four sides, as their control points
        let sides: [Vec<(f64, f64, f64)>; 4] = [
            (0..=m).map(|j| at(0, j)).collect(),
            (0..=m).map(|j| at(n, j)).collect(),
            (0..=n).map(|i| at(i, 0)).collect(),
            (0..=n).map(|i| at(i, m)).collect(),
        ];
        let one_point = |side: &Vec<(f64, f64, f64)>| side.iter().all(|p| *p == (0.0, -30.0, 0.0));
        assert_eq!(
            sides.iter().filter(|side| one_point(side)).count(),
            1,
            "{sides:?}"
        );
        // the side across runs from one line's start to the other's
        let corners: Vec<Vec3> = [(0, 0), (n, 0), (0, m), (n, m)]
            .iter()
            .map(|&(i, j)| {
                let (x, y, z) = at(i, j);
                v(x, y, z)
            })
            .collect();
        for p in [a, b] {
            assert!(
                corners.iter().any(|q| q.distance(p) < TOL.fit),
                "{p:?} is no corner of the net: {corners:?}"
            );
        }
        let k = Kernel::default();
        for d in [-12.0, 12.0, -1.0, 1.0] {
            assert_eq!(
                certify_regular(&k, &s, d, None).unwrap(),
                Regularity::Regular,
                "d={d}"
            );
        }
    }

    /// solidcraft#17053: two u-curves that meet at one end (a quarter arc and a line rising
    /// from its end) and one v-curve across their other ends. Where the v-curve ends on the arc
    /// only to rounding, a hair inside its start (the end of a line in a sketch on a tilted
    /// plane), it crosses the arc at its end all the same: the patch builds and passes through
    /// that corner, as it does where the v-curve ends exactly at the arc's start or a hair
    /// outside it. Before, the hair inside became a knot that far from the surface's edge and
    /// the build failed (status 1001, or "knots must not decrease"). The side where the arc and
    /// the line meet is that point, stored once: computed from each curve's end it was a side a
    /// rounding long whose control points zigzag, a net that doubles back on itself (SMLib's
    /// test #5), so that Stitch refused the face.
    #[test]
    fn one_cross_curve_ending_on_a_curve_to_rounding_crosses_it_at_its_end() {
        use crate::surface::surface::assert_valid::fails_net_fold_test;
        use crate::surface::surface::Surface as Whole;
        let r = 1500.0;
        let arc = move |t: f64| {
            let a = std::f64::consts::FRAC_PI_2 * (1.0 + t);
            v(r * det::cos(a), r * det::sin(a), 0.0)
        };
        let (corner, top) = (v(-r, 0.0, 0.0), v(-3000.0, 1500.0, 5000.0));
        for dx in [0.0, 1e-9, -1e-12, -1e-9, -1e-6] {
            let end = v(dx, r, 0.0);
            let s = network_surface(
                &Kernel::default(),
                vec![curve(arc), line(corner, top)],
                vec![line(top, end)],
                TOL,
            )
            .unwrap_or_else(|e| panic!("dx {dx}: {e:?}"))
            .unwrap_or_else(|e| panic!("dx {dx}: {e:?}"));
            assert!(
                !fails_net_fold_test(&Kernel::default(), &Whole::from(s.clone())).unwrap(),
                "dx {dx}: the net doubles back"
            );
            let s = s.nurb.as_ref().unwrap();
            let (n, m) = (s.n(), s.m());
            let at = |i: usize, j: usize| {
                let c = s.cpt(i, j).unwrap();
                v(c.x, c.y, c.z)
            };
            let sides: [Vec<Vec3>; 4] = [
                (0..=m).map(|j| at(0, j)).collect(),
                (0..=m).map(|j| at(n, j)).collect(),
                (0..=n).map(|i| at(i, 0)).collect(),
                (0..=n).map(|i| at(i, m)).collect(),
            ];
            let one_point = |side: &Vec<Vec3>| {
                side.iter().all(|p| *p == side[0]) && side[0].distance(corner) < 1e-9
            };
            assert_eq!(
                sides.iter().filter(|side| one_point(side)).count(),
                1,
                "dx {dx}: {sides:?}"
            );
            let (du, dv) = domain(s);
            let corners = [
                eval(s, du[0], dv[0]),
                eval(s, du[1], dv[0]),
                eval(s, du[0], dv[1]),
                eval(s, du[1], dv[1]),
            ];
            for p in [v(0.0, r, 0.0), top] {
                assert!(
                    corners.iter().any(|q| q.distance(p) < TOL.fit),
                    "dx {dx}: {p:?} is no corner: {corners:?}"
                );
            }
        }
        // Curves that end apart (by more than the crossing tolerance) keep the side between
        // their ends: no side of the net is one point.
        let lifted = v(-r, 0.0, 0.5);
        let s = built(
            vec![curve(arc), line(lifted, top)],
            vec![line(top, v(0.0, r, 0.0))],
        );
        let (n, m) = (s.n(), s.m());
        let at = |i: usize, j: usize| {
            let c = s.cpt(i, j).unwrap();
            v(c.x, c.y, c.z)
        };
        for side in [
            (0..=m).map(|j| at(0, j)).collect::<Vec<_>>(),
            (0..=m).map(|j| at(n, j)).collect(),
            (0..=n).map(|i| at(i, 0)).collect(),
            (0..=n).map(|i| at(i, m)).collect(),
        ] {
            assert!(side.iter().any(|p| *p != side[0]), "{side:?}");
        }
        // A v-curve ending well along the arc still crosses one curve at its end and the other
        // partway: refused, as before.
        let along = arc(0.3);
        assert_eq!(
            refused(vec![curve(arc), line(corner, top)], vec![line(top, along)]),
            NetworkSurfaceRefusal::CrossEndAndPartway
        );
    }

    /// solidcraft#17053: two radii of a quarter disc that meet at its centre, and the arc across
    /// their other ends as the one v-curve, fill the quarter disc: flat, inside it, with its
    /// area. The side at the centre is that point; built from both radii's ends, the arc's sag
    /// carried along the patch to it and the patch came out 1.5 % short of the disc.
    #[test]
    fn one_curved_cross_curve_over_two_curves_that_meet_fills_the_patch() {
        let r = 10.0;
        let arc = move |t: f64| {
            v(
                r * det::cos(std::f64::consts::FRAC_PI_2 * t),
                r * det::sin(std::f64::consts::FRAC_PI_2 * t),
                0.0,
            )
        };
        let s = built(
            vec![
                line(Vec3::ZERO, v(r, 0.0, 0.0)),
                line(Vec3::ZERO, v(0.0, r, 0.0)),
            ],
            vec![curve(arc)],
        );
        for q in grid(&s, 20) {
            assert!(
                q.z.abs() < 1e-9 && q.length() <= r + 1e-4,
                "{q:?} off the quarter disc"
            );
        }
        let quarter = area(&s, 200);
        let want = std::f64::consts::PI * r * r / 4.0;
        assert!(
            (quarter - want).abs() < 1e-3 * want,
            "quarter disc area {quarter} vs {want}"
        );
    }

    /// A 3 × 3 network: the Gordon surface passes through all six curves (within the fit
    /// tolerance), the interior ones included.
    #[test]
    fn gordon_surface_passes_through_every_curve() {
        let z = |x: f64, y: f64| 0.05 * x * x - 0.03 * y * y + 0.02 * x * y;
        let ux: Vec<f64> = vec![0.0, 4.0, 10.0];
        let vy: Vec<f64> = vec![0.0, 3.0, 8.0];
        let ucurve = |y: f64| move |t: f64| v(10.0 * t, y, z(10.0 * t, y));
        let vcurve = |x: f64| move |t: f64| v(x, 8.0 * t, z(x, 8.0 * t));
        let s = built(
            vy.iter().map(|&y| curve(ucurve(y))).collect(),
            ux.iter().rev().map(|&x| curve(vcurve(x))).collect(),
        );
        // The surface's iso-curves at the crossing parameters are the given curves.
        let (du, dv) = domain(&s);
        for &y in &vy {
            let f = ucurve(y);
            // Find the v of this curve by its start point.
            let start = f(0.0);
            let off = |w: f64| eval(&s, du[0], w).distance(start);
            let mut w = (0..=1000)
                .map(|k| dv[0] + (dv[1] - dv[0]) * f64::from(k) / 1000.0)
                .min_by(|a, b| off(*a).total_cmp(&off(*b)))
                .unwrap();
            let (mut lo, mut hi) = ((w - 0.002).max(dv[0]), (w + 0.002).min(dv[1]));
            for _ in 0..100 {
                let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
                if off(a) < off(b) {
                    hi = b;
                } else {
                    lo = a;
                }
            }
            w = (lo + hi) / 2.0;
            for k in 0..=20 {
                let q = eval(&s, du[0] + (du[1] - du[0]) * f64::from(k) / 20.0, w);
                assert!(
                    dist_to(q, &f) < 1e-4,
                    "y = {y}: {q:?} is {} off",
                    dist_to(q, &f)
                );
            }
        }
        for q in grid(&s, 10) {
            assert!(
                (q.z - z(q.x, q.y)).abs() < 0.05,
                "{q:?} strays from the network's surface"
            );
        }
    }

    /// A plane face along the x axis (normal +z, the face on the −y side): a frame for G1 and G2.
    struct Plane;
    impl CrossFace for Plane {
        fn frame(&mut self, _: Vec3, _: Vec3) -> Option<FaceFrame> {
            Some(FaceFrame {
                normal: v(0.0, 0.0, 1.0),
                outward: v(0.0, 1.0, 0.0),
                form: [0.0; 3],
            })
        }
    }

    /// A face whose normal is shorter than the moved code's floor ([`UNIT_FLOOR`]): refused as
    /// having no normal, as the SolidCraft copy refused it, not made unit.
    #[test]
    fn a_face_normal_below_the_unit_floor_is_refused() {
        struct Faint;
        impl CrossFace for Faint {
            fn frame(&mut self, _: Vec3, _: Vec3) -> Option<FaceFrame> {
                Some(FaceFrame {
                    normal: v(0.0, 0.0, 5e-10),
                    outward: v(0.0, 1.0, 0.0),
                    form: [0.0; 3],
                })
            }
        }
        let faint = NetworkCurve {
            curve: Box::new(F(|t: f64| lerp(v(0.0, 0.0, 0.0), v(10.0, 0.0, 0.0), t))),
            condition: Some(Condition::new(
                Continuity::G1,
                Box::new(Faint) as Box<dyn CrossFace>,
            )),
        };
        let r = refused(
            vec![faint, line(v(0.0, 5.0, 0.0), v(10.0, 5.0, 0.0))],
            vec![],
        );
        assert_eq!(r, NetworkSurfaceRefusal::FaceNoNormal { curve: u_id(0) });
        assert!(unit(v(2e-9, 0.0, 0.0)).is_some());
        assert!(unit(v(1e-9, 0.0, 0.0)).is_none());
    }

    /// A cylinder of radius R about the x axis, the face below its edge at (y = R, z = 0): it
    /// leaves the edge straight up (+z), bending toward the axis.
    struct Cylinder(f64);
    impl CrossFace for Cylinder {
        fn frame(&mut self, at: Vec3, _tangent: Vec3) -> Option<FaceFrame> {
            let n = unit(v(0.0, at.y, at.z))?;
            // Outward normal n; curvature −1/R in the direction around the axis, none along it.
            Some(FaceFrame {
                normal: n,
                outward: v(0.0, 0.0, 1.0),
                form: [0.0, 0.0, -1.0 / self.0],
            })
        }
    }

    fn deriv_v(s: &Surface, u: f64, h: f64) -> (Vec3, Vec3) {
        let f: Vec<Vec3> = (0..4).map(|k| eval(s, u, f64::from(k) * h)).collect();
        (
            (f[0] * -3.0 + f[1] * 4.0 - f[2]) / (2.0 * h),
            (f[0] * 2.0 - f[1] * 5.0 + f[2] * 4.0 - f[3]) / (h * h),
        )
    }

    /// G1: the surface leaves a plane edge tangent to the plane. G2 against a cylinder: the
    /// surface's normal curvature across the edge is the cylinder's, 1/R; with G1 only it is
    /// not.
    #[test]
    fn g1_and_g2_conditions_meet_the_face() {
        let edge = |c: Box<dyn CrossFace>, g| NetworkCurve {
            curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
            condition: Some(Condition::new(g, c)),
        };
        let s = built(
            vec![
                edge(Box::new(Plane), Continuity::G1),
                line(v(0.0, 10.0, 5.0), v(10.0, 10.0, 5.0)),
            ],
            vec![],
        );
        for k in 0..=10 {
            let u = f64::from(k) / 10.0;
            let (d1, _) = deriv_v(&s, u, 1e-5);
            let angle = det::asin(d1.z / d1.length()).to_degrees().abs();
            assert!(
                angle < 1e-3 && d1.y > 0.0,
                "u = {u}: leaves the plane at {angle}°"
            );
        }
        let r = 10.0;
        let cyl = |g| {
            let edge = NetworkCurve {
                curve: Box::new(F(move |t: f64| v(10.0 * t, r, 0.0))),
                condition: Some(Condition::new(
                    g,
                    Box::new(Cylinder(r)) as Box<dyn CrossFace>,
                )),
            };
            built(
                vec![edge, line(v(0.0, 3.0, 12.0), v(10.0, 3.0, 12.0))],
                vec![],
            )
        };
        let curvature = |s: &Surface, u: f64| {
            let (d1, d2) = deriv_v(s, u, 1e-4);
            // Curvature of the v-curve: |d1 × d2| / |d1|³.
            d1.cross(d2).length() / det::powi(d1.length(), 3)
        };
        let g2 = cyl(Continuity::G2);
        for k in 0..=4 {
            let kappa = curvature(&g2, f64::from(k) / 4.0);
            assert!(
                (kappa - 1.0 / r).abs() < 1e-3 / r,
                "G2: curvature {kappa} vs {}",
                1.0 / r
            );
        }
        let g1 = cyl(Continuity::G1);
        let kappa = curvature(&g1, 0.5);
        assert!(
            (kappa - 1.0 / r).abs() > 0.1 / r,
            "G1 alone does not match the curvature: {kappa}"
        );
    }

    /// A Coons patch with a G1 edge: the side curves leave the plane tangent to it (arcs), so the
    /// patch does too; a side curve that leaves it at an angle is refused, named.
    #[test]
    fn crossing_curves_must_agree_with_a_g1_face() {
        let edge = || NetworkCurve {
            curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
            condition: Some(Condition::new(
                Continuity::G1,
                Box::new(Plane) as Box<dyn CrossFace>,
            )),
        };
        // Arcs in x = const from (y, z) = (0, 0), tangent to +y, to (10, 5): centre (0, 12.5).
        let side = |x: f64| {
            move |t: f64| {
                let a = -std::f64::consts::FRAC_PI_2 + t * 0.927_295_218_001_612_2;
                v(x, 12.5 * det::cos(a), 12.5 + 12.5 * det::sin(a))
            }
        };
        let far = line(v(0.0, 10.0, 5.0), v(10.0, 10.0, 5.0));
        let s = built(vec![edge(), far], vec![curve(side(0.0)), curve(side(10.0))]);
        for k in 0..=10 {
            let (d1, _) = deriv_v(&s, f64::from(k) / 10.0, 1e-5);
            let angle = det::asin(d1.z / d1.length()).to_degrees().abs();
            assert!(angle < 0.01, "leaves the plane at {angle}°");
        }
        let far = line(v(0.0, 10.0, 5.0), v(10.0, 10.0, 5.0));
        let steep = line(v(0.0, 0.0, 0.0), v(0.0, 10.0, 5.0));
        let err = refused(vec![edge(), far], vec![steep, curve(side(10.0))]);
        assert!(
            matches!(err, NetworkSurfaceRefusal::LeavesFace { v, u, .. } if v == v_id(0) && u == u_id(0)),
            "{err:?}"
        );
    }

    /// Two straight pieces end to end, run by length, with a joint where they meet.
    struct TwoLines([Vec3; 3]);
    impl TwoLines {
        fn split(&self) -> f64 {
            let [a, b, c] = self.0;
            a.distance(b) / (a.distance(b) + b.distance(c))
        }
    }
    impl NetCurve for TwoLines {
        fn point(&mut self, t: f64) -> Option<Vec3> {
            let [a, b, c] = self.0;
            let j = self.split();
            Some(if t <= j {
                lerp(a, b, t / j)
            } else {
                lerp(b, c, (t - j) / (1.0 - j))
            })
        }

        fn joints(&self) -> Vec<f64> {
            vec![self.split()]
        }
    }

    /// A cross curve that crosses a G1 edge partway along, at a corner of its own, and runs on
    /// past the edge (#24163): the surface uses only its piece inside the network, so its
    /// tangent there is that piece's, not the mean of the two pieces at the corner. The piece
    /// inside is flat, along +y in the plane z = 0: the network is the flat square (built, not
    /// refused as leaving the face at 13.3°, half the 26.6° between the pieces). A smooth cross
    /// curve run on past the edge (the arc of `crossing_curves_must_agree_with_a_g1_face`
    /// continued below it) still builds the same surface as the arc that starts on the edge.
    #[test]
    fn a_cross_curve_with_a_corner_on_a_g1_edge_takes_the_tangent_of_its_piece_inside() {
        let edge = || NetworkCurve {
            curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
            condition: Some(Condition::new(
                Continuity::G1,
                Box::new(Plane) as Box<dyn CrossFace>,
            )),
        };
        let cornered = NetworkCurve {
            curve: Box::new(TwoLines([
                v(0.0, -10.0, 5.0),
                v(0.0, 0.0, 0.0),
                v(0.0, 10.0, 0.0),
            ])),
            condition: None,
        };
        let s = built(
            vec![edge(), line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0))],
            vec![cornered, line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0))],
        );
        for q in grid(&s, 20) {
            assert!(q.z.abs() < 1e-6, "{q:?} off the flat square");
        }
        // The arc from (y, z) = (0, 0), tangent to +y, to (10, 5) (centre (0, 12.5)), and the
        // same circle continued 0.4 rad below the edge: the edge crosses it partway along.
        let arc = |x: f64, from: f64| {
            move |t: f64| {
                let a = -std::f64::consts::FRAC_PI_2 + from + t * (0.927_295_218_001_612_2 - from);
                v(x, 12.5 * det::cos(a), 12.5 + 12.5 * det::sin(a))
            }
        };
        let far = || line(v(0.0, 10.0, 5.0), v(10.0, 10.0, 5.0));
        let on = built(
            vec![edge(), far()],
            vec![curve(arc(0.0, 0.0)), curve(arc(10.0, 0.0))],
        );
        let past = built(
            vec![edge(), far()],
            vec![curve(arc(0.0, -0.4)), curve(arc(10.0, 0.0))],
        );
        for k in 0..=10 {
            let (d1, _) = deriv_v(&past, f64::from(k) / 10.0, 1e-5);
            let angle = det::asin(d1.z / d1.length()).to_degrees().abs();
            assert!(
                angle < 0.01,
                "run on past the edge: leaves the plane at {angle}°"
            );
        }
        let gap = grid(&on, 20)
            .iter()
            .zip(grid(&past, 20))
            .map(|(p, q)| p.distance(q))
            .fold(0.0f64, f64::max);
        // within the fitting tolerance: the one-sided second difference is of first order in
        // the step (at most 1e-3 of the length), where the central one was of second
        assert!(
            gap < TOL.fit,
            "run on past the edge: {gap} from the arc on it"
        );
        // A kept part shorter than the curve's step (#24482 review): 10 mm along +y, then on
        // 10 m rising at atan(6/8) = 36.9°. The 10 mm are 1e-3 of the length, about one step
        // (a quarter of a 256th), so a stencil of the full step from either end of them would
        // read the rising piece; read within them, the tangent is +y at both ends.
        let short = NetworkCurve {
            curve: Box::new(TwoLines([
                v(0.0, 0.0, 0.0),
                v(0.0, 10.0, 0.0),
                v(0.0, 8010.0, 6000.0),
            ])),
            condition: None,
        };
        let Ok(mut t) = Track::new(v_id(0), short) else {
            panic!("the curve of two lines is measured");
        };
        let joint = 10.0 / 10010.0;
        assert!(t.step > joint / 2.0, "step {} vs kept {joint}", t.step);
        for s in [0.0, joint] {
            let Ok((d1, _)) = t.ders(s, [0.0, joint]) else {
                panic!("derivatives at {s}");
            };
            assert!(
                d1.y > 0.0 && d1.z.abs() < 1e-9 * d1.length(),
                "at {s}: {d1:?} leaves the kept piece"
            );
        }
    }

    /// `c` with its condition at the tangent strength `strength` (#24168).
    fn strong(mut c: NetworkCurve<'_>, strength: f64) -> NetworkCurve<'_> {
        if let Some(k) = c.condition.as_mut() {
            k.strength = strength;
        }
        c
    }

    /// `S_u`, `S_v` and `S_vv` at `(u, w)`, exact from the surface's spline.
    fn partials_v(s: &Surface, u: f64, w: f64) -> (Vec3, Vec3, Vec3) {
        let d = s.derivs(u, w, Side::Left, Side::Left, false, 1, 2).unwrap();
        (d[1][0], d[0][1], d[0][2])
    }

    /// A Coons patch with a G1 edge at the tangent strength `strength` (#24168): the edge along
    /// x on the plane z = 0 (outward +y), the far curve `(10 t, 10, 5 + 2 t²)` rising along it,
    /// and arcs in x = 0 and x = 10 leaving the plane tangent to it (+y) up to the far curve's
    /// ends. An arc tangent to +y at the origin through `(y, z) = (10, h)` has its centre at
    /// `(0, R)`, `R = (100 + h²) / (2 h)`, and turns from −90° to `atan2(h − R, 10)`. The step to
    /// the far curve changes along the edge, so the field is not in the fitting space.
    fn arcs_patch(strength: f64) -> Surface {
        let edge = strong(
            NetworkCurve {
                curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(Plane) as Box<dyn CrossFace>,
                )),
            },
            strength,
        );
        let side = |x: f64, h: f64| {
            let r = (100.0 + h * h) / (2.0 * h);
            let start = -std::f64::consts::FRAC_PI_2;
            let sweep = det::atan2(h - r, 10.0) - start;
            curve(move |t: f64| {
                let (sn, cs) = det::sin_cos(start + t * sweep);
                v(x, r * cs, r + r * sn)
            })
        };
        let far = curve(|t: f64| v(10.0 * t, 10.0, 5.0 + 2.0 * t * t));
        built(vec![edge, far], vec![side(0.0, 5.0), side(10.0, 7.0)])
    }

    /// Tangent strength on one direction (#24168), on [`arcs_patch`]: the surface leaves the
    /// plane tangent to it at strengths 0.25, 0.5, 2 and 3, within 0.01° (the field is fitted
    /// within 1e-4 of its size, about 0.006°, as at strength 1). Its cross derivative along the
    /// edge is the strength times the one at strength 1, at the crossings (the edge's ends) and
    /// between them. The field's data are `σ` times strength 1's: the natural tangent scaled,
    /// the crossing curves' end speeds scaled, so the corrections too (the crossings' shifts
    /// are rounding here: the arcs meet the curves exactly). The fit is linear in its data and
    /// its tolerance scales with the field, so it refines alike and the fitted field is `σ`
    /// times strength 1's everywhere, to rounding (1e-9 of the field), in its breaks (every
    /// eighth of the edge) and between them.
    #[test]
    fn tangent_strength_scales_the_cross_derivative_one_way() {
        let one = arcs_patch(1.0);
        let (du, dv) = domain(&one);
        for sigma in [0.25, 0.5, 2.0, 3.0] {
            let s = arcs_patch(sigma);
            assert_eq!(domain(&s), (du, dv));
            let size = (0..=40)
                .map(|k| partials_v(&one, du[0] + (du[1] - du[0]) * f64::from(k) / 40.0, dv[0]).1)
                .fold(0.0f64, |m, d| m.max(d.length()));
            let mut worst = [0.0f64; 2];
            let mut steepest = 0.0f64;
            for k in 0..=40 {
                let u = du[0] + (du[1] - du[0]) * f64::from(k) / 40.0;
                let (_, d, _) = partials_v(&s, u, dv[0]);
                let angle = det::asin(d.z.abs() / d.length()).to_degrees();
                steepest = steepest.max(angle);
                assert!(angle < 0.01 && d.y > 0.0, "σ = {sigma}, u = {u}: {angle}°");
                let (_, d1, _) = partials_v(&one, u, dv[0]);
                let off = d.distance(d1 * sigma) / (sigma * size);
                let at_break = k % 5 == 0;
                let slot = usize::from(!at_break);
                worst[slot] = worst[slot].max(off);
            }
            eprintln!(
                "σ = {sigma}: {steepest:.2e}° off the plane; |S_v − σ S_v(1)| / σ|S_v(1)| at breaks {:e}, between {:e}",
                worst[0], worst[1]
            );
            assert!(worst[0] < 1e-9 && worst[1] < 1e-9, "σ = {sigma}: {worst:?}");
        }
    }

    /// A wall (#24168): the edge along x at the foot of the vertical face y = 0 (the surface
    /// leaves it straight up, +z), the neighbouring curve 10 mm to the side at the same height.
    /// Across two curves the section is the quadratic with the edge's value and tangent and the
    /// neighbour's value: the tangent is `σ` times the step's length up, `T = (0, 0, 10 σ)`, the
    /// step `D = (0, 10, 0)`, so `z(v) = 10 σ v (1 − v)`. It rises `σ |D| / 4 = 2.5 σ` mm above
    /// the neighbour at mid-section, falling with the strength. The edge and the neighbour are
    /// lines and the field is constant, all in the fitting space, so the fits are exact and the
    /// overshoot is that to rounding (1e-9 mm).
    #[test]
    fn a_weaker_tangent_rises_less_above_a_neighbour_beside_a_wall() {
        let wall = || {
            Given(|_: Vec3| FaceFrame {
                normal: v(0.0, 1.0, 0.0),
                outward: v(0.0, 0.0, 1.0),
                form: [0.0; 3],
            })
        };
        let mut last = f64::INFINITY;
        for sigma in [3.0, 2.0, 1.0, 0.5, 0.25, 0.1] {
            let edge = strong(
                NetworkCurve {
                    curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                    condition: Some(Condition::new(
                        Continuity::G1,
                        Box::new(wall()) as Box<dyn CrossFace>,
                    )),
                },
                sigma,
            );
            let s = built(
                vec![edge, line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0))],
                vec![],
            );
            let (du, dv) = domain(&s);
            let top = (0..=200)
                .map(|k| {
                    let w = dv[0] + (dv[1] - dv[0]) * f64::from(k) / 200.0;
                    eval(&s, (du[0] + du[1]) / 2.0, w).z
                })
                .fold(f64::NEG_INFINITY, f64::max);
            eprintln!(
                "wall: strength {sigma}, {top} mm above the neighbour (want {})",
                2.5 * sigma
            );
            assert!((top - 2.5 * sigma).abs() < 1e-9, "σ = {sigma}: {top}");
            assert!(top < last, "σ = {sigma}: {top} not below {last}");
            last = top;
        }
    }

    /// G2 with a tangent strength (#24168), against the cylinder of radius r = 10 of
    /// [`g1_and_g2_conditions_meet_the_face`]. The normal part of the second cross derivative is
    /// `II(σ d, σ d) = σ² II(d, d)` and the tangent `σ d`, so the normal curvature across the
    /// edge, `S_vv·N / |S_v|²`, is the face's `−1/r` at any strength. A loft (the field alone)
    /// and a Coons patch whose crossing curves are arcs of the cylinder (they follow its
    /// curvature, and their new end speed adds an acceleration along themselves only). Each
    /// field is constant along the straight edge, in the fitting space, and the crossing
    /// curves' end derivatives are the fits' end conditions, so the curvature is the face's to
    /// rounding (1e-6 of 1/r).
    ///
    /// The loft overhangs at 2 and does not fold (#24168 review): its section is the cubic with
    /// the edge's value, tangent `T = σ a ẑ` (`a = |D| = √193`, `D = (0, −7, 12)`), second
    /// derivative `K = −19.3 σ² ŷ` (the face's `σ² a² / r` toward the axis) and the far line's
    /// value, so with `E = D − T − K/2` its derivative is `S_v = T + K v + 3 E v²`. Its part
    /// along `D` reaches 0 at the far line at `σ = 1.3612` (the old check refused 2 there), but
    /// the section lies in the plane x = 0 square to `S_u` and `S_v` misses 0: its y part is 0 at
    /// `v = 0` and `v = 0.814`, where its z part is `σ a = 27.8` and −3.6. The surface is regular,
    /// `|S_u × S_v| / |S_u|` at least 2.54 mm per unit at 2 (the closed form at the same points),
    /// and the loft builds at 0.5, 1.3 and 2, as does the Coons patch, whose crossing arcs hold
    /// the sections.
    #[test]
    fn g2_with_a_tangent_strength_keeps_the_face_curvature() {
        let r = 10.0;
        let edge = |sigma: f64| {
            strong(
                NetworkCurve {
                    curve: Box::new(F(move |t: f64| v(10.0 * t, r, 0.0))),
                    condition: Some(Condition::new(
                        Continuity::G2,
                        Box::new(Cylinder(r)) as Box<dyn CrossFace>,
                    )),
                },
                sigma,
            )
        };
        let arc = |x: f64| {
            curve(move |t: f64| {
                let (sn, cs) = det::sin_cos(1.2 * t);
                v(x, r * cs, r * sn)
            })
        };
        let (sn, cs) = det::sin_cos(1.2);
        let far = || line(v(0.0, 3.0, 12.0), v(10.0, 3.0, 12.0));
        let a = 193.0_f64.sqrt();
        let sigma = 2.0;
        let closed = (0..=800)
            .map(|j| {
                let w = f64::from(j) / 800.0;
                let y = -19.3 * sigma * sigma * w + 3.0 * (9.65 * sigma * sigma - 7.0) * w * w;
                let z = sigma * a + 3.0 * (12.0 - sigma * a) * w * w;
                (y * y + z * z).sqrt()
            })
            .fold(f64::INFINITY, f64::min);
        let (least, steady) = least_normal(&built(vec![edge(sigma), far()], vec![]));
        eprintln!("G2 loft, σ = 2: |S_u × S_v| / |S_u| at least {least} (closed form {closed})");
        assert!(
            (least - closed).abs() < 1e-6 && steady,
            "{least} vs {closed}"
        );
        for sigma in [0.5, 1.3, 2.0] {
            let coons = built(
                vec![
                    edge(sigma),
                    line(v(0.0, r * cs, r * sn), v(10.0, r * cs, r * sn)),
                ],
                vec![arc(0.0), arc(10.0)],
            );
            let made = [
                ("coons", coons),
                ("loft", built(vec![edge(sigma), far()], vec![])),
            ];
            for (name, s) in made.iter().map(|(n, s)| (*n, s)) {
                let (du, dv) = domain(s);
                let mut worst = 0.0f64;
                for k in 0..=8 {
                    let u = du[0] + (du[1] - du[0]) * f64::from(k) / 8.0;
                    let (su, d1, d2) = partials_v(s, u, dv[0]);
                    let n = unit(su.cross(d1)).unwrap();
                    let kappa = d2.dot(n) / d1.length_squared();
                    worst = worst.max((kappa.abs() - 1.0 / r).abs() * r);
                    assert!(
                        (kappa.abs() - 1.0 / r).abs() < 1e-6 / r,
                        "{name}, σ = {sigma}, u = {u}: normal curvature {kappa} vs {}",
                        1.0 / r
                    );
                }
                eprintln!("G2 {name}, σ = {sigma}: |κ − 1/r| r at most {worst:e}");
            }
        }
    }

    /// Tangent strength on curves of both directions (#24168), on [`both_ways_strong`] (the
    /// plane, and the saddle that bends differently at the corner): at strengths 0.25, 0.5, 2
    /// and 3 on the first u-curve, on the first v-curve and on both, and 0.5 on one with 2 on
    /// the other, the surface leaves both faces tangent along both edges within 0.01°, as at
    /// strength 1. The cross derivative where the first u-curve meets the last v-curve is that
    /// v-curve's end speed, scaled by the u-curve's strength alone: `σ_u` times strength 1's
    /// there, to rounding (the corner of two plain curves is a crossing, a break of every fit).
    #[test]
    fn tangent_strength_both_ways_leaves_both_faces_tangent() {
        let mut cases: Vec<[f64; 2]> = Vec::new();
        for s in [0.25, 0.5, 2.0, 3.0] {
            cases.extend([[s, 1.0], [1.0, s], [s, s]]);
        }
        cases.extend([[0.5, 2.0], [2.0, 0.5]]);
        for c in [0.0, 0.01] {
            let one = both_ways(c);
            let (du, dv) = domain(&one);
            let (_, far1, _) = partials_v(&one, du[1], dv[0]);
            for strengths in &cases {
                let s = both_ways_strong(c, *strengths);
                assert_eq!(domain(&s), (du, dv));
                let mut worst = [0.0f64; 2];
                for k in 0..=40 {
                    let f = f64::from(k) / 40.0;
                    let (u, w) = (du[0] + (du[1] - du[0]) * f, dv[0] + (dv[1] - dv[0]) * f);
                    let off_u = normal_off(&s, u, dv[0], v(0.0, 0.0, 1.0));
                    let q = eval(&s, du[0], w);
                    let off_v = normal_off(&s, du[0], w, v(-c * q.y, 0.0, 1.0));
                    worst = [worst[0].max(off_u), worst[1].max(off_v)];
                    assert!(
                        off_u < 0.01 && off_v < 0.01,
                        "c = {c}, {strengths:?}: {off_u}° off the plane, {off_v}° off the saddle at {f}"
                    );
                }
                let (_, far, _) = partials_v(&s, du[1], dv[0]);
                let off = far.distance(far1 * strengths[0]) / (strengths[0] * far1.length());
                eprintln!(
                    "both ways c = {c}, {strengths:?}: {:.2e}° off the plane, {:.2e}° off the saddle, S_v at the crossing off σ_u times by {off:.1e}",
                    worst[0], worst[1]
                );
                assert!(
                    off < 1e-9,
                    "c = {c}, {strengths:?}: {far:?} vs {far1:?}: {off:e}"
                );
            }
        }
    }

    /// The corners of the known surfaces (#24168, [`conditions_both_ways_on_known_surfaces`])
    /// with tangent strengths 0.5 and 2 on the curve, on the cross curve and on both: the
    /// surface stays tangent to the known surface along both conditioned edges within 0.01°
    /// (the fields' tolerance). Away from the edges it is not the known surface: a strength
    /// other than 1 asks for another tangent length.
    #[test]
    fn tangent_strength_at_known_corners_stays_tangent() {
        let g1 = [true, false, true, false];
        for (name, kn) in [
            ("bilinear", bilinear(0.0)),
            ("sphere cap", sphere_cap()),
            ("torus patch", torus_patch()),
        ] {
            for strengths in [
                [0.5, 1.0],
                [1.0, 0.5],
                [0.5, 0.5],
                [2.0, 1.0],
                [1.0, 2.0],
                [2.0, 2.0],
            ] {
                let (us, vs) = known_curves(&kn, &[0.0, 1.0], &[0.0, 1.0], g1, even);
                let us = us.into_iter().map(|c| strong(c, strengths[0])).collect();
                let vs = vs.into_iter().map(|c| strong(c, strengths[1])).collect();
                let s = built(us, vs);
                let (angles, _) = known_report(&s, &kn, g1);
                eprintln!(
                    "{name}, {strengths:?}: {:.2e}° off along the edges",
                    angles[0]
                );
                assert!(angles[0] < 0.01, "{name}, {strengths:?}: {angles:?}");
            }
        }
    }

    /// Strength 1 is the construction without a strength (#24168): it takes the path that
    /// scales nothing. A strength one part in 2^40 above 1 takes the scaled path (end factors on
    /// the placements, the natural tangent multiplied) and gives the same surface to within
    /// 1e-9 mm, one way ([`arcs_patch`]) and both ways ([`both_ways_strong`]): the scaled path
    /// meets the plain one at 1.
    #[test]
    fn strength_one_is_the_construction_without_it() {
        let near = 1.0 + det::powi(2.0, -40);
        let gap = |a: &Surface, b: &Surface| {
            grid(a, 20)
                .iter()
                .zip(grid(b, 20))
                .map(|(p, q)| p.distance(q))
                .fold(0.0, f64::max)
        };
        let one_way = gap(&arcs_patch(1.0), &arcs_patch(near));
        let both = gap(
            &both_ways_strong(0.01, [1.0, 1.0]),
            &both_ways_strong(0.01, [near, near]),
        );
        eprintln!("strength 1 against 1 + 2^-40: {one_way:e} mm one way, {both:e} mm both ways");
        assert!(one_way < 1e-9 && both < 1e-9, "{one_way:e} {both:e}");
    }

    /// A tangent strength that is not a number from 0.1 to 3 is refused, naming the curve
    /// (#24168); the two bounds themselves build.
    #[test]
    fn strengths_out_of_range_are_refused() {
        let edge = |sigma: f64| {
            strong(
                NetworkCurve {
                    curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                    condition: Some(Condition::new(
                        Continuity::G1,
                        Box::new(Plane) as Box<dyn CrossFace>,
                    )),
                },
                sigma,
            )
        };
        let far = || line(v(0.0, 10.0, 5.0), v(10.0, 10.0, 5.0));
        for sigma in [
            0.0,
            0.099,
            -1.0,
            3.001,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let r = refused(vec![far(), edge(sigma)], vec![]);
            assert!(
                matches!(r, NetworkSurfaceRefusal::StrengthOutOfRange { curve, strength }
                    if curve == u_id(1) && (strength.to_bits() == sigma.to_bits())),
                "{sigma}: {r:?}"
            );
            // on a cross curve too, named in its own family
            let r = refused(
                vec![line(v(0.0, -1.0, 0.0), v(0.0, 11.0, 0.0))],
                vec![edge(sigma)],
            );
            assert!(
                matches!(r, NetworkSurfaceRefusal::StrengthOutOfRange { curve, .. } if curve == v_id(0)),
                "{sigma}: {r:?}"
            );
        }
        // The bounds build: the far line at (y, z) = (10, 20), where `α = σ 10 / √500` stays
        // below 2 up to 3 (at (10, 5) it is `3 · 10 / √125 = 2.68`, an overhang that builds as
        // well, [`a_strength_on_the_far_curve`]).
        for sigma in [MIN_STRENGTH, MAX_STRENGTH] {
            built(
                vec![edge(sigma), line(v(0.0, 10.0, 20.0), v(10.0, 10.0, 20.0))],
                vec![],
            );
        }
    }

    /// A face whose frame is given in closed form along an edge: its unit normal, outward
    /// direction and second fundamental form at a point (#23840 tests).
    struct Given<G: FnMut(Vec3) -> FaceFrame>(G);
    impl<G: FnMut(Vec3) -> FaceFrame> CrossFace for Given<G> {
        fn frame(&mut self, at: Vec3, _tangent: Vec3) -> Option<FaceFrame> {
            Some((self.0)(at))
        }
    }

    /// The angle (degrees) between the surface's normal at `(u, w)` and `n`, either sense, by
    /// central differences.
    fn normal_off(s: &Surface, u: f64, w: f64, n: Vec3) -> f64 {
        // the surface's own first derivatives (a difference quotient would span the short end
        // spans at a corner)
        let d = s.derivs(u, w, Side::Left, Side::Left, false, 1, 1).unwrap();
        let (su, sv) = (d[1][0], d[0][1]);
        let m = su.cross(sv);
        det::asin(m.cross(n).length() / (m.length() * n.length())).to_degrees()
    }

    /// The first u-curve and the first v-curve both G1 (#23840), the network the square
    /// [0, 10]^2 with its far curves z = 2 t^2 rising from the plane z = 0. With `c` = 0 both
    /// faces are that plane; with `c` = 0.01 the face beside the first v-curve is the saddle
    /// z = c x y over x < 0, tangent to the plane at the corner but bending differently there
    /// (its II(t, b) is c / (1 + c^2 y^2) where the plane's is 0). The last u-curve then starts
    /// along the saddle's slope, dz/dx = 10 c at (0, 10).
    fn both_ways(c: f64) -> Surface {
        both_ways_strong(c, [1.0, 1.0])
    }

    /// [`both_ways`] with the tangent strengths `[σ_u, σ_v]` on the first u-curve and the first
    /// v-curve (#24168).
    fn both_ways_strong(c: f64, [su, sv]: [f64; 2]) -> Surface {
        let plane = Given(|_: Vec3| FaceFrame {
            normal: v(0.0, 0.0, 1.0),
            outward: v(0.0, 1.0, 0.0),
            form: [0.0; 3],
        });
        let saddle = Given(move |at: Vec3| {
            let norm = (1.0 + det::powi(c * at.y, 2)).sqrt();
            FaceFrame {
                normal: v(-c * at.y, 0.0, 1.0) / norm,
                outward: v(1.0, 0.0, c * at.y) / norm,
                form: [0.0, c / (norm * norm), 0.0],
            }
        });
        let u0 = strong(
            NetworkCurve {
                curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(plane) as Box<dyn CrossFace>,
                )),
            },
            su,
        );
        let v0 = strong(
            NetworkCurve {
                curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(saddle) as Box<dyn CrossFace>,
                )),
            },
            sv,
        );
        // the far curves meet at (10, 10, 2 + 100 c)
        let u1 = curve(move |t: f64| v(10.0 * t, 10.0, 100.0 * c * t + 2.0 * t * t));
        let v1 = curve(move |t: f64| v(10.0, 10.0 * t, (2.0 + 100.0 * c) * t * t));
        built(vec![u0, u1], vec![v0, v1])
    }

    /// G1 on a curve and a cross curve that meet at a corner (#23840): the surface leaves both
    /// faces tangent to them all along both edges, within 0.01° (the fit's own tolerance, 1e-4
    /// of the cross derivative, is about 0.006°), also where the faces bend differently at the
    /// corner (the saddle), which the twist leaves to the fit's first span.
    #[test]
    fn conditions_on_both_ways_leave_both_faces_tangent() {
        for c in [0.0, 0.01] {
            let s = both_ways(c);
            let (du, dv) = domain(&s);
            for k in 0..=40 {
                let f = f64::from(k) / 40.0;
                let (u, w) = (du[0] + (du[1] - du[0]) * f, dv[0] + (dv[1] - dv[0]) * f);
                // along the first u-curve the plane's normal; along the first v-curve the saddle's
                let p = eval(&s, u, dv[0]);
                let off_u = normal_off(&s, u, dv[0], v(0.0, 0.0, 1.0));
                assert!(off_u < 0.01, "c = {c}: {off_u}° off the plane at {p:?}");
                let q = eval(&s, du[0], w);
                let off_v = normal_off(&s, du[0], w, v(-c * q.y, 0.0, 1.0));
                assert!(off_v < 0.01, "c = {c}: {off_v}° off the saddle at {q:?}");
            }
        }
    }

    /// G1 on the first curve of each direction with curves inside the network: five u-curves
    /// and two v-curves of the flat square [0, 10]^2, the first of each against the plane z = 0.
    /// The u-curves put knots inside the v-direction's plain interpolation, which the v-fit takes
    /// with its other breaks. The surface is the plane.
    #[test]
    fn conditions_on_both_ways_with_curves_inside() {
        let plane = |outward: Vec3| {
            Given(move |_: Vec3| FaceFrame {
                normal: v(0.0, 0.0, 1.0),
                outward,
                form: [0.0; 3],
            })
        };
        let flat = |a: Vec3, b: Vec3| curve(move |t: f64| lerp(a, b, t));
        let mut us = vec![NetworkCurve {
            curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
            condition: Some(Condition::new(
                Continuity::G1,
                Box::new(plane(v(0.0, 1.0, 0.0))) as Box<dyn CrossFace>,
            )),
        }];
        for y in [2.5, 5.0, 7.5, 10.0] {
            us.push(flat(v(0.0, y, 0.0), v(10.0, y, 0.0)));
        }
        let vs = vec![
            NetworkCurve {
                curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(plane(v(1.0, 0.0, 0.0))) as Box<dyn CrossFace>,
                )),
            },
            flat(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0)),
        ];
        let s = built(us, vs);
        let (du, dv) = domain(&s);
        for i in 0..=10 {
            for j in 0..=10 {
                let (u, w) = (
                    du[0] + (du[1] - du[0]) * f64::from(i) / 10.0,
                    dv[0] + (dv[1] - dv[0]) * f64::from(j) / 10.0,
                );
                let p = eval(&s, u, w);
                assert!(p.z.abs() < 1e-9, "{p:?} off the plane");
            }
        }
    }

    /// The network of [`a_face_bending_sharply_at_a_corner_is_local`]: the flat square
    /// [0, 10]^2, the first u-curve G1 against the plane z = 0, the first v-curve G1 against
    /// z = c x y e^(-(x^2 + y^2) / r^2) over x < 0; and that face's slope along x = 0.
    fn sharp_corner(c: f64, r: f64) -> (Surface, impl Fn(f64) -> f64) {
        let (us, vs) = sharp_curves(c, r, [false, false]);
        (built(us, vs), move |y: f64| {
            c * y * det::exp(-y * y / (r * r))
        })
    }

    /// The curves of [`sharp_corner`]; with `far` the last u-curve (y = 10) and the last
    /// v-curve (x = 10) G1 against the plane z = 0 beyond them too.
    fn sharp_curves<'a>(
        c: f64,
        r: f64,
        far: [bool; 2],
    ) -> (Vec<NetworkCurve<'a>>, Vec<NetworkCurve<'a>>) {
        let plane = |outward: Vec3| {
            Given(move |_: Vec3| FaceFrame {
                normal: v(0.0, 0.0, 1.0),
                outward,
                form: [0.0; 3],
            })
        };
        // along x = 0: f_x = c y g and f_xy = c g (1 - 2 y^2 / r^2), g = e^(-y^2 / r^2)
        let bump = Given(move |at: Vec3| {
            let g = det::exp(-at.y * at.y / (r * r));
            let (fx, fxy) = (c * at.y * g, c * g * (1.0 - 2.0 * at.y * at.y / (r * r)));
            let norm = (1.0 + fx * fx).sqrt();
            FaceFrame {
                normal: v(-fx, 0.0, 1.0) / norm,
                outward: v(1.0, 0.0, fx) / norm,
                form: [0.0, fxy / (norm * norm), 0.0],
            }
        });
        let u0 = NetworkCurve {
            curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
            condition: Some(Condition::new(
                Continuity::G1,
                Box::new(plane(v(0.0, 1.0, 0.0))) as Box<dyn CrossFace>,
            )),
        };
        let v0 = NetworkCurve {
            curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
            condition: Some(Condition::new(
                Continuity::G1,
                Box::new(bump) as Box<dyn CrossFace>,
            )),
        };
        let edge = |a: Vec3, b: Vec3, outward: Option<Vec3>| NetworkCurve {
            curve: Box::new(F(move |t: f64| lerp(a, b, t))),
            condition: outward
                .map(|o| Condition::new(Continuity::G1, Box::new(plane(o)) as Box<dyn CrossFace>)),
        };
        let u1 = edge(
            v(0.0, 10.0, 0.0),
            v(10.0, 10.0, 0.0),
            far[0].then(|| v(0.0, -1.0, 0.0)),
        );
        let v1 = edge(
            v(10.0, 0.0, 0.0),
            v(10.0, 10.0, 0.0),
            far[1].then(|| v(-1.0, 0.0, 0.0)),
        );
        (vec![u0, u1], vec![v0, v1])
    }

    /// The bending face of [`sharp_curves`] along x = 0: its slope `f_x` and twist `f_xy` at `y`.
    fn sharp_face(c: f64, r: f64, y: f64) -> (f64, f64) {
        let g = det::exp(-y * y / (r * r));
        (c * y * g, c * g * (1.0 - 2.0 * y * y / (r * r)))
    }

    /// The fields' fit tolerance on the networks of [`sharp_curves`]: 1e-4 of the largest
    /// field, and every field there is the step to the curve across, 10 mm per unit.
    const SHARP_TOL_DER: f64 = 1e-3;

    /// How far the surface of [`sharp_curves`] may rise off the plane beyond 5 r, where every
    /// face is flat. Every curve and the plane faces' fields have z = 0, and a fit of zero data
    /// is zero, so only the bending face's field gives height. With the weights adding to 1
    /// ([`Weighted`]) the corners' twists cancel, and the height is `β(u) ρ_v(v) w_v` with `ρ_v`
    /// that field less its values at the crossings (0 at y = 0, below 1e-8 at y = 10). Beyond
    /// 5 r the field is below 10 c 5 r e^-25 (1e-8 for c, r ≤ 10) plus its fit error: within
    /// `SHARP_TOL_DER` at the fit's samples of each span ([`SAMPLES`]), and taken as 16/9 of it
    /// between them (the Hermite remainder `t²(1 − t)²` seen at the quarter points alone; the
    /// samples bound no other shape). `β` is at most 1/4 (`u (1 − u)`; with
    /// both v-curves conditioned `u (1 − u)²`, at most 4/27) and `w_v` at most 1. The weighted
    /// terms' fit adds up to `TOL.fit`.
    const SHARP_FLAT: f64 = 0.25 * (16.0 / 9.0 * SHARP_TOL_DER + 1e-8) + TOL.fit;

    /// G1 on a curve and a cross curve that meet at a corner where one face bends sharply and
    /// the other not at all (#23840). At the corner the faces are tangent, and their twists
    /// differ by c x 10 x 10 against fields of 10 (up to 1000 times the field). The surface
    /// leaves both faces tangent along both edges within 0.01° (the fields' tolerance, 1e-4 of
    /// the field, is about 0.006°), also at 1e-2 to 1e-7 of the edge from the corner, inside
    /// and outside the corner's smallest cell. Just inside the edges (0.5 % and 2 % in, half
    /// the edge or more from the corner) the tilt is within [`sharp_inside_bounds`]. The corner
    /// stays local: beyond 5 r from it, where both faces are flat, the surface is the plane.
    /// (Fed into the blends across the patch, the faces' mean twist made the middle sag by up
    /// to 9 mm.)
    ///
    /// Test change (#24604): c = 30 was refused as not fitted, its bending face's field (slope
    /// up to 3000 per unit at the corner, varying on the scale r) beyond 512 equal spans of the
    /// v-direction. The fit now refines only where it misses, which fits that field near the
    /// corner in few spans; the bounds below are derived for any c, so c = 30 is held to them
    /// as the others are.
    #[test]
    fn a_face_bending_sharply_at_a_corner_is_local() {
        for c in [0.3, 1.0, 3.0, 10.0, 30.0] {
            for r in [0.5, 1.0, 2.0] {
                let (s, slope) = sharp_corner(c, r);
                let (du, dv) = domain(&s);
                let at =
                    |f: f64, g: f64| (du[0] + (du[1] - du[0]) * f, dv[0] + (dv[1] - dv[0]) * g);
                // more samples near the corner, where the faces differ
                let near = (2..=7).map(|k| det::powi(10.0, -k));
                let along = (0..=80).map(|k| det::powi(f64::from(k) / 80.0, 2));
                for f in along.chain(near) {
                    let (u, w) = at(f, f);
                    let p = eval(&s, u, dv[0]);
                    let off_u = normal_off(&s, u, dv[0], v(0.0, 0.0, 1.0));
                    assert!(
                        off_u < 0.01,
                        "c = {c}, r = {r}: {off_u}° off the plane at {p:?}"
                    );
                    let q = eval(&s, du[0], w);
                    let off_v = normal_off(&s, du[0], w, v(-slope(q.y), 0.0, 1.0));
                    assert!(
                        off_v < 0.01,
                        "c = {c}, r = {r}: {off_v}° off the bending face at {q:?}"
                    );
                }
                for k in 20..=40 {
                    let f = f64::from(k) / 40.0;
                    for d in [0.005, 0.02] {
                        let (plane_bound, bend_bound) = sharp_inside_bounds(c, r, f, d);
                        let (u, w) = at(f, d);
                        let off = normal_off(&s, u, w, v(0.0, 0.0, 1.0));
                        assert!(
                            off < plane_bound,
                            "c = {c}, r = {r}: {off}° off the plane {d} in at {f}, bound {plane_bound}°"
                        );
                        let (u, w) = at(d, f);
                        let q = eval(&s, u, w);
                        let (fx, fxy) = sharp_face(c, r, q.y);
                        let off = normal_off(&s, u, w, v(-fx, -q.x * fxy, 1.0));
                        assert!(
                            off < bend_bound,
                            "c = {c}, r = {r}: {off}° off the bending face {d} in at {f}, bound {bend_bound}°"
                        );
                    }
                }
                for i in 0..=20 {
                    for j in 0..=20 {
                        let (u, w) = at(f64::from(i) / 20.0, f64::from(j) / 20.0);
                        let p = eval(&s, u, w);
                        assert!(
                            p.y < 5.0 * r || p.z.abs() < 1e-6,
                            "c = {c}, r = {r}: {p:?} off the plane"
                        );
                    }
                }
            }
        }
        // No test reaches CornerNotFitted, and none can cheaply: the corner's cell needs
        // `tol_der / (CORNER_PEAK s)` for a residual slope `s` at the corner, and goes below the
        // break floor (4e-12) only for `s` near 1e9 times the fields' tolerance. Away from the
        // corner the terms are the fields' splines times a weight that is smooth at the scale of
        // the distance to the corner, which the graded mesh resolves.
    }

    /// The bounds (degrees) on the tilt of [`sharp_curves`]'s surface at the fraction `f` along
    /// an edge and `d` in from it: off the plane inside its edge (v = d), and off the bending
    /// face inside its edge (u = d). The surface maps `(u, v)` to about `(10 u, 10 v)` in the
    /// plane, and its height is `β(u) ρ(v) w_v` ([`SHARP_FLAT`]), with `β = u (1 − u)`,
    /// `w_v = v² / (u² + v²)` and `ρ` the bending face's field less its crossings' values:
    /// `|ρ(v)| ≤ D v` and `|ρ'| ≤ D` with `D = 100 c` (its twist at the corner in network units;
    /// the field is `10 sin atan f_x`).
    ///
    /// Inside the plane's edge ([`Weighted`]): `w_v ≤ d² / u²` and `∂_v w_v ≤ 2 d / u²`, so
    /// `|∂_v z| ≤ β (D d · 2 d + D d²) / u² = 3 β D d² / u²`, the remainder after the squared
    /// weight; and `|∂_u z| ≤ (|1 − 2u| + 2β / u) D d³ / u²`. Inside the bending face's edge the
    /// face's normal at the same point is `(−f_x, −x f_xy, 1)`, and the surface's slopes differ
    /// from it by `|f_x| (2 d + 3 d² / v²)` across (the across operator's own curvature, `2 d`,
    /// which G1 leaves free, and the weight's `3 d² / v²`) and `d² (10 |f_xy| (1 + d / v²) +
    /// 2 |f_x| d / v³)` along. Each bound is the angle of those slopes over 10 mm per unit,
    /// times a safety factor of 1.25 for the steps taken as exact (the plane map, the normal
    /// taken from the slopes alone), plus 0.01° for the fits.
    fn sharp_inside_bounds(c: f64, r: f64, f: f64, d: f64) -> (f64, f64) {
        let big_d = 100.0 * c;
        let beta = f * (1.0 - f);
        let zv = 3.0 * beta * big_d * d * d / (f * f);
        let zu = ((1.0 - 2.0 * f).abs() + 2.0 * beta / f) * big_d * d * d * d / (f * f);
        // the angle (degrees) of a slope (mm per mm)
        let angle = |slope: f64| (1.25 * det::atan(slope)).to_degrees() + 0.01;
        let (fx, fxy) = sharp_face(c, r, 10.0 * f);
        let across = fx.abs() * (2.0 * d + 3.0 * d * d / (f * f));
        let along =
            d * d * (10.0 * fxy.abs() * (1.0 + d / (f * f)) + 2.0 * fx.abs() * d / (f * f * f));
        (
            angle(det::hypot(zu, zv) / 10.0),
            angle(det::hypot(across, along)),
        )
    }

    /// Three and four sides G1 on [`sharp_curves`] (#23840): the far u-curve, and then the far
    /// v-curve too, against the plane, so the bending face's field meets two conditioned
    /// curves (`a = v (1 − v)`) and at its corner the faces disagree. Tangent to its face along
    /// every conditioned edge within 0.01° (the fields' tolerance, about 0.006°), also near the
    /// corners; flat beyond 5 r within [`SHARP_FLAT`]. (With the weight `b` the plain distance
    /// from a field's own edge, the weights added to less than 1 and the mean twist stayed in
    /// the surface: 0.27 mm off the plane beyond 5 r at c = 1, 2.7 mm at c = 10.)
    #[test]
    fn conditions_on_three_and_four_sides_where_the_faces_disagree() {
        for far in [[true, false], [true, true]] {
            for c in [1.0, 10.0] {
                for r in [0.5, 1.0, 2.0] {
                    let (us, vs) = sharp_curves(c, r, far);
                    let s = built(us, vs);
                    let (du, dv) = domain(&s);
                    let at =
                        |f: f64, g: f64| (du[0] + (du[1] - du[0]) * f, dv[0] + (dv[1] - dv[0]) * g);
                    let near = (2..=7).map(|k| det::powi(10.0, -k));
                    let along = (0..=80).map(|k| det::powi(f64::from(k) / 80.0, 2));
                    let up = v(0.0, 0.0, 1.0);
                    for f in along.chain(near).flat_map(|f| [f, 1.0 - f]) {
                        let mut edges = vec![("first u", at(f, 0.0)), ("last u", at(f, 1.0))];
                        if far[1] {
                            edges.push(("last v", at(1.0, f)));
                        }
                        for (name, (u, w)) in edges {
                            let off = normal_off(&s, u, w, up);
                            assert!(off < 0.01, "{far:?} c = {c}, r = {r}: {off}° off the plane on the {name} curve at {f}");
                        }
                        let (u, w) = at(0.0, f);
                        let q = eval(&s, u, w);
                        let off = normal_off(&s, u, w, v(-sharp_face(c, r, q.y).0, 0.0, 1.0));
                        assert!(
                            off < 0.01,
                            "{far:?} c = {c}, r = {r}: {off}° off the bending face at {q:?}"
                        );
                    }
                    for i in 0..=20 {
                        for j in 0..=20 {
                            let (u, w) = at(f64::from(i) / 20.0, f64::from(j) / 20.0);
                            let p = eval(&s, u, w);
                            assert!(
                                p.y < 5.0 * r || p.z.abs() < SHARP_FLAT,
                                "{far:?} c = {c}, r = {r}: {p:?} off the plane, bound {SHARP_FLAT}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The same network given with its curves reversed and in the other order, both ways
    /// (#23840): the network orders and orients them, so the surface is the same, to rounding.
    #[test]
    fn conditions_both_ways_with_curves_reversed_and_out_of_order() {
        struct Rev(Box<dyn NetCurve>);
        impl NetCurve for Rev {
            fn point(&mut self, t: f64) -> Option<Vec3> {
                self.0.point(1.0 - t)
            }
        }
        let flip = |cs: Vec<NetworkCurve<'static>>| -> Vec<NetworkCurve<'static>> {
            cs.into_iter()
                .rev()
                .map(|c| NetworkCurve {
                    curve: Box::new(Rev(c.curve)),
                    condition: c.condition,
                })
                .collect()
        };
        let kn = sphere_cap();
        let (qs, ps) = (&[0.0, 0.4, 1.0], &[0.0, 0.25, 0.6, 1.0]);
        let g1 = [true, false, true, false];
        let (us, vs) = known_curves(&kn, qs, ps, g1, even);
        let plain = built(us, vs);
        let (us, vs) = known_curves(&kn, qs, ps, g1, even);
        let (mut us, vs) = (flip(us), flip(vs));
        // and the u-curves out of order
        us.swap(0, 1);
        let other = built(us, vs);
        let (du, dv) = domain(&plain);
        let (eu, ev) = domain(&other);
        let lerp1 = |r: [f64; 2], f: f64| r[0] + (r[1] - r[0]) * f;
        // the second surface may run either way in each direction
        let gap = [(false, false), (false, true), (true, false), (true, true)]
            .iter()
            .map(|&(fu, fv)| {
                let mut worst = 0.0f64;
                for i in 0..=20 {
                    for j in 0..=20 {
                        let (a, b) = (f64::from(i) / 20.0, f64::from(j) / 20.0);
                        let p = eval(&plain, lerp1(du, a), lerp1(dv, b));
                        let (a, b) = (if fu { 1.0 - a } else { a }, if fv { 1.0 - b } else { b });
                        worst = worst.max(p.distance(eval(&other, lerp1(eu, a), lerp1(ev, b))));
                    }
                }
                worst
            })
            .fold(f64::INFINITY, f64::min);
        assert!(gap < 1e-9, "{gap}");
    }

    /// A known surface `K(p, q)` over `[0, 1]²` (#23840 tests): its point and first partials,
    /// the parameters of a point on it, and for any point the distance to it and its unit normal
    /// at the nearest point.
    #[derive(Clone)]
    struct Known {
        k: std::rc::Rc<dyn Fn(f64, f64) -> Vec3>,
        dk: std::rc::Rc<dyn Fn(f64, f64) -> (Vec3, Vec3)>,
        inv: std::rc::Rc<dyn Fn(Vec3) -> (f64, f64)>,
        near: std::rc::Rc<dyn Fn(Vec3) -> (f64, Vec3)>,
    }

    /// The bilinear surface `(10 p + shear q, 10 sin 60° q, 3 p q)`: over a rectangle with no
    /// shear, a 60° parallelogram with a shear of 5. Its sides are straight and run at constant
    /// speed, so arc length is its own parameter. Over the rectangle its cross-boundary fields
    /// are the network's natural tangents (the step to the next curve, square to the curve) and
    /// lie in the network's spaces with its curves: the construction gives it back to the fits'
    /// tolerance. Over the parallelogram the natural tangent takes the step's whole length,
    /// not its part square to the curve, and the corrections at the crossings are linear: the
    /// field is off by at most 0.0152 per unit (`√(75 + 9p²) − √(100 + 9p²)` less its chord at
    /// p = 1/2), and the surface by at most a quarter of that (the largest `β`), 0.0038 mm.
    fn bilinear(shear: f64) -> Known {
        let h = 10.0 * det::sin(std::f64::consts::FRAC_PI_3);
        let dk = move |p: f64, q: f64| (v(10.0, 0.0, 3.0 * q), v(shear, h, 3.0 * p));
        Known {
            k: std::rc::Rc::new(move |p, q| v(10.0 * p + shear * q, h * q, 3.0 * p * q)),
            dk: std::rc::Rc::new(dk),
            inv: std::rc::Rc::new(move |x: Vec3| {
                let q = x.y / h;
                ((x.x - shear * q) / 10.0, q)
            }),
            near: std::rc::Rc::new(move |x: Vec3| {
                let q = x.y / h;
                let p = (x.x - shear * q) / 10.0;
                let (a, b) = dk(p, q);
                // the height off it bounds the distance
                ((x.z - 3.0 * p * q).abs(), unit(a.cross(b)).unwrap())
            }),
        }
    }

    /// A cap of the sphere of radius 20 about (5, 5, −15), over the square [0, 10]².
    fn sphere_cap() -> Known {
        let (c, r) = (v(5.0, 5.0, -15.0), 20.0);
        let z =
            move |x: f64, y: f64| (r * r - (x - 5.0) * (x - 5.0) - (y - 5.0) * (y - 5.0)).sqrt();
        Known {
            k: std::rc::Rc::new(move |p, q| v(10.0 * p, 10.0 * q, z(10.0 * p, 10.0 * q) - 15.0)),
            dk: std::rc::Rc::new(move |p, q| {
                let (x, y) = (10.0 * p, 10.0 * q);
                let h = z(x, y);
                (
                    v(10.0, 0.0, -10.0 * (x - 5.0) / h),
                    v(0.0, 10.0, -10.0 * (y - 5.0) / h),
                )
            }),
            inv: std::rc::Rc::new(|x: Vec3| (x.x / 10.0, x.y / 10.0)),
            near: std::rc::Rc::new(move |x: Vec3| {
                ((x.distance(c) - r).abs(), unit(x - c).unwrap())
            }),
        }
    }

    /// A patch of the torus of radii 20 and 8 about the z axis: `θ = 0.5 p`, `φ = q − 0.3`.
    fn torus_patch() -> Known {
        let (big, small) = (20.0, 8.0);
        let at = move |p: f64, q: f64| {
            let (st, ct) = det::sin_cos(0.5 * p);
            let (sf, cf) = det::sin_cos(q - 0.3);
            (st, ct, sf, cf)
        };
        Known {
            k: std::rc::Rc::new(move |p, q| {
                let (st, ct, sf, cf) = at(p, q);
                let w = big + small * cf;
                v(w * ct, w * st, small * sf)
            }),
            dk: std::rc::Rc::new(move |p, q| {
                let (st, ct, sf, cf) = at(p, q);
                let w = big + small * cf;
                (
                    v(-w * st, w * ct, 0.0) * 0.5,
                    v(-small * sf * ct, -small * sf * st, small * cf),
                )
            }),
            inv: std::rc::Rc::new(move |x: Vec3| {
                let theta = det::atan2(x.y, x.x);
                let phi = det::atan2(x.z, det::hypot(x.x, x.y) - big);
                (theta / 0.5, phi + 0.3)
            }),
            near: std::rc::Rc::new(move |x: Vec3| {
                let ring = unit(v(x.x, x.y, 0.0)).unwrap() * big;
                ((x.distance(ring) - small).abs(), unit(x - ring).unwrap())
            }),
        }
    }

    /// The face of `kn` beside its side `q = 0` (`side` 0), `q = 1` (1), `p = 0` (2) or `p = 1`
    /// (3): its normal, and its tangent across the side, into the patch, as outward direction.
    fn known_face(kn: &Known, side: usize) -> Box<dyn CrossFace> {
        let (dk, inv) = (kn.dk.clone(), kn.inv.clone());
        Box::new(Given(move |at: Vec3| {
            let (p, q) = inv(at);
            let (kp, kq) = dk(p, q);
            let outward = match side {
                0 => kq,
                1 => -kq,
                2 => kp,
                _ => -kp,
            };
            FaceFrame {
                normal: unit(kp.cross(kq)).unwrap(),
                outward,
                form: [0.0; 3],
            }
        }))
    }

    /// The network of `kn`'s curves `q = qs[i]` (u-curves) and `p = ps[j]` (v-curves), each
    /// running at the speed `speed` gives its parameter; the sides in `g1` (`q = 0`, `q = 1`,
    /// `p = 0`, `p = 1`) G1 against `kn` beyond them.
    fn known_curves<'a>(
        kn: &Known,
        qs: &[f64],
        ps: &[f64],
        g1: [bool; 4],
        speed: fn(f64) -> f64,
    ) -> (Vec<NetworkCurve<'a>>, Vec<NetworkCurve<'a>>) {
        let cond =
            |side: usize| g1[side].then(|| Condition::new(Continuity::G1, known_face(kn, side)));
        let side_of = |i: usize, n: usize, first: usize| {
            if i == 0 {
                Some(first)
            } else if i + 1 == n {
                Some(first + 1)
            } else {
                None
            }
        };
        let us = qs
            .iter()
            .enumerate()
            .map(|(i, &q)| {
                let k = kn.k.clone();
                NetworkCurve {
                    curve: Box::new(F(move |t: f64| k(speed(t), q))),
                    condition: side_of(i, qs.len(), 0).and_then(cond),
                }
            })
            .collect();
        let vs = ps
            .iter()
            .enumerate()
            .map(|(j, &p)| {
                let k = kn.k.clone();
                NetworkCurve {
                    curve: Box::new(F(move |t: f64| k(p, speed(t)))),
                    condition: side_of(j, ps.len(), 2).and_then(cond),
                }
            })
            .collect();
        (us, vs)
    }

    fn even(t: f64) -> f64 {
        t
    }

    /// The worst angle (degrees) between the surface's normal and `kn`'s nearest normal at 0,
    /// 0.5 % and 2 % of the domain in from each side of `s` that lies on a G1 side of `kn`
    /// (`g1` as in [`known_curves`]), over 41 points along it; and the worst distance from the
    /// surface to `kn` on a 21 × 21 grid.
    fn known_report(s: &Surface, kn: &Known, g1: [bool; 4]) -> ([f64; 3], f64) {
        type Side = Box<dyn Fn(f64, f64) -> (f64, f64)>;
        let (du, dv) = domain(s);
        let lerp1 = |r: [f64; 2], f: f64| r[0] + (r[1] - r[0]) * f;
        let mut worst = [0.0f64; 3];
        // each side of s: a point on it at f along, and in by g
        let sides: Vec<Side> = vec![
            Box::new(move |f, g| (lerp1(du, f), lerp1(dv, g))),
            Box::new(move |f, g| (lerp1(du, f), lerp1(dv, 1.0 - g))),
            Box::new(move |f, g| (lerp1(du, g), lerp1(dv, f))),
            Box::new(move |f, g| (lerp1(du, 1.0 - g), lerp1(dv, f))),
        ];
        for side in &sides {
            let (p, q) = (kn.inv)({
                let (a, b) = side(0.5, 0.0);
                eval(s, a, b)
            });
            let on = [
                q.abs() < 1e-6,
                (q - 1.0).abs() < 1e-6,
                p.abs() < 1e-6,
                (p - 1.0).abs() < 1e-6,
            ];
            if !on.iter().zip(g1).any(|(o, g)| *o && g) {
                continue;
            }
            for (w, g) in worst.iter_mut().zip([0.0, 0.005, 0.02]) {
                for k in 0..=40 {
                    let (a, b) = side(f64::from(k) / 40.0, g);
                    let (_, n) = (kn.near)(eval(s, a, b));
                    *w = w.max(normal_off(s, a, b, n));
                }
            }
        }
        let far = grid(s, 20)
            .iter()
            .map(|p| (kn.near)(*p).0)
            .fold(0.0, f64::max);
        (worst, far)
    }

    /// Conditions both ways on known surfaces (#23840): the surface through a known surface's
    /// curves, G1 against it on a curve and a cross curve, is tangent to it along both and just
    /// inside them, and close to it. The bilinear surface lies in the network's spaces, so it
    /// comes back to the fits' tolerance (1e-5 mm, tangent 1e-4 of the field: about 0.006°):
    /// on the curves, inside, and everywhere. On the sphere cap and the torus the edges are
    /// tangent to that tolerance. Inside, the surface's section across an edge is the across
    /// operator's: the quadratic `g` with the known section `f`'s value and slope at the edge
    /// and its value at the far curve. Their difference has `e(0) = e'(0) = e(1) = 0` and
    /// `e''' = f'''`, so `e''(0) = −f'''/3` and `e'(δ)` is about `|f'''| δ / 3`. A circle of
    /// radius `ρ` run at speed `s` has `|f'''| = s³ / ρ²`, so the normal parts by about
    /// `(s / ρ)² δ / 3` radians a fraction `δ` in. The sphere cap's sections are circles of
    /// radius 19.36 to 20 run at up to 10.35 mm per unit, `(s / ρ)² ≤ 0.286`; the torus patch's
    /// are circles of radius 8 run at 8 (and of radius `w` run at `w / 2`), `(s / ρ)² ≤ 1`.
    /// The weights' remainder is second order in `δ` and, where the faces agree, carries no
    /// twist disagreement. The bound takes that estimate times 1.5 for the steps taken as
    /// exact, plus 0.01° for the fits.
    #[test]
    fn conditions_both_ways_on_known_surfaces() {
        let g1 = [true, false, true, false];
        let kn = bilinear(0.0);
        let (us, vs) = known_curves(&kn, &[0.0, 1.0], &[0.0, 1.0], g1, even);
        let s = built(us, vs);
        let (angles, far) = known_report(&s, &kn, g1);
        eprintln!("bilinear: angles {angles:?}, distance {far:e}");
        assert!(
            angles.iter().all(|a| *a < 0.01) && far < 1e-5,
            "{angles:?} {far}"
        );
        for (name, kn, bend) in [
            ("sphere cap", sphere_cap(), 0.286_f64),
            ("torus patch", torus_patch(), 1.0),
        ] {
            let (us, vs) = known_curves(&kn, &[0.0, 1.0], &[0.0, 1.0], g1, even);
            let s = built(us, vs);
            let (angles, _) = known_report(&s, &kn, g1);
            assert!(angles[0] < 0.01, "{name}: {angles:?}");
            for (a, d) in angles.iter().zip([0.0_f64, 0.005, 0.02]).skip(1) {
                let bound = 0.01 + (1.5 * bend * d / 3.0).to_degrees();
                assert!(*a < bound, "{name}: {a}° at {d} in, bound {bound}°");
            }
        }
    }

    /// The expected height of [`both_ways`]`(0.0)` (#23840): both faces are the plane z = 0
    /// and the far curves `z = 2 t²` over 10 mm, so every field lies in the plane and the
    /// weighted parts add no height. The height is the coarse Boolean sum's, `z₁(u) v² + z₁(v)
    /// u² − 2 u² v²`, with `z₁(x)` the far curve's height at the fraction `x` of its length, and
    /// its derivatives.
    fn planes_height(u: f64, w: f64) -> (f64, f64, f64) {
        // arc length of (10 t, 2 t²): ∫ √(100 + 16 t²)
        let len = |t: f64| t / 2.0 * (100.0 + 16.0 * t * t).sqrt() + 12.5 * det::asinh(0.4 * t);
        let total = len(1.0);
        let at = |x: f64| {
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..80 {
                let m = (lo + hi) / 2.0;
                if len(m) / total < x {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            (lo + hi) / 2.0
        };
        // z₁ and its derivative by the fraction of length: dt/dx = total / speed
        let z1 = |x: f64| {
            let t = at(x);
            (2.0 * t * t, 4.0 * t * total / (100.0 + 16.0 * t * t).sqrt())
        };
        let ((zu, dzu), (zw, dzw)) = (z1(u), z1(w));
        (
            zu * w * w + zw * u * u - 2.0 * u * u * w * w,
            dzu * w * w + 2.0 * zw * u - 4.0 * u * w * w,
            2.0 * zu * w + dzw * u * u - 4.0 * u * u * w,
        )
    }

    /// Two plane faces with far curves `z = 2 t²` (#23840; the network a review found 2.9° off
    /// the plane 0.5 % inside an edge): the height is the coarse Boolean sum's
    /// ([`planes_height`]) to the fits' tolerance, at the centre `0.5 z₁(0.5) − 0.125`, and its
    /// slopes across both edges at 0, 0.5 % and 2 % in are that sum's to the fields' tolerance
    /// (1e-4 of the field, 10 mm per unit). The weighted parts lie in the plane and tilt
    /// nothing.
    #[test]
    fn planes_with_rising_far_curves_keep_the_coarse_height() {
        let s = both_ways(0.0);
        let (du, dv) = domain(&s);
        let at = |f: f64, g: f64| (du[0] + (du[1] - du[0]) * f, dv[0] + (dv[1] - dv[0]) * g);
        let (cu, cw) = at(0.5, 0.5);
        let centre = eval(&s, cu, cw).z;
        let want = planes_height(0.5, 0.5).0;
        // Every field and its coarse part lie in the plane (z = 0, and a fit of zero data is
        // zero), so the height comes from the two far curves alone, each fitted within
        // TOL.fit and blended across with weights that add to 1 (`1 − v²` and `v²`); the
        // crossing points are exact.
        assert!(
            (centre - want).abs() < 2.0 * TOL.fit,
            "centre {centre} vs {want}"
        );
        let mut worst = [0.0f64; 3];
        for k in 0..=40 {
            let f = f64::from(k) / 40.0;
            for (slot, g) in worst.iter_mut().zip([0.0, 0.005, 0.02]) {
                for (a, b) in [(f, g), (g, f)] {
                    let (u, w) = at(a, b);
                    let d = s.derivs(u, w, Side::Left, Side::Left, false, 1, 1).unwrap();
                    let (z, zu, zw) = planes_height(a, b);
                    let off = (d[0][0].z - z)
                        .abs()
                        .max((d[1][0].z - zu).abs())
                        .max((d[0][1].z - zw).abs());
                    *slot = slot.max(off);
                }
            }
        }
        assert!(worst.iter().all(|w| *w < 1e-3), "{worst:?}");
    }

    /// The far-end corners and all four sides (#23840), on the bilinear surface over the
    /// rectangle: G1 on the last u-curve and the last v-curve, on the first u-curve and the last
    /// v-curve, and on all four sides, with two curves each way and with curves inside. Each is
    /// tangent on and inside every G1 side to the fields' tolerance (0.01°). Along the far sides
    /// the curves cross at an angle other than square (`K_p · K_q = 9 p q`), and the natural
    /// tangent takes the step's whole length: between the crossings the field is off by at most
    /// 0.0098 per unit (`√(75 + 9p²) − √(75 + 9p² − 81p²/109)` less its chord at p = 1/2) and
    /// the surface by a quarter of that (the largest `β`), 0.0025 mm. (With four sides each
    /// field meets two conditioned curves and its weight `a = s (1 − s)`. The weights add to 1
    /// on any number of sides ([`Weighted`]), so the corners' twists cancel.)
    #[test]
    fn conditions_both_ways_at_far_corners_and_on_all_sides() {
        type Case<'c> = (&'c str, [bool; 4], &'c [f64], &'c [f64]);
        let kn = bilinear(0.0);
        let cases: [Case; 5] = [
            (
                "last u, last v",
                [false, true, false, true],
                &[0.0, 1.0],
                &[0.0, 1.0],
            ),
            (
                "first u, last v",
                [true, false, false, true],
                &[0.0, 1.0],
                &[0.0, 1.0],
            ),
            ("four sides", [true; 4], &[0.0, 1.0], &[0.0, 1.0]),
            (
                "four sides, curves inside",
                [true; 4],
                &[0.0, 0.3, 0.7, 1.0],
                &[0.0, 0.5, 1.0],
            ),
            (
                "first u, first v, inside",
                [true, false, true, false],
                &[0.0, 0.4, 1.0],
                &[0.0, 0.25, 0.6, 1.0],
            ),
        ];
        for (name, g1, qs, ps) in cases {
            let (us, vs) = known_curves(&kn, qs, ps, g1, even);
            let s = built(us, vs);
            let (angles, far) = known_report(&s, &kn, g1);
            eprintln!("{name}: angles {angles:?}, distance {far:e}");
            assert!(
                angles.iter().all(|a| *a < 0.01) && far < 0.0025,
                "{name}: {angles:?} {far}"
            );
        }
        // the sphere cap with all four sides G1: tangent along every side
        let kn = sphere_cap();
        let (us, vs) = known_curves(&kn, &[0.0, 1.0], &[0.0, 1.0], [true; 4], even);
        let s = built(us, vs);
        let (angles, far) = known_report(&s, &kn, [true; 4]);
        eprintln!("sphere cap, four sides: angles {angles:?}, distance {far:e}");
        assert!(angles[0] < 0.01, "{angles:?}");
    }

    /// Curves that run at uneven speeds (`(t + t²) / 2`, half to three halves the mean), first
    /// cells of 1 % of each direction, and the 60° parallelogram (#23840). The network measures
    /// arc length, so on the rectangle the surface is the bilinear one to the fits' tolerance;
    /// on the parallelogram it is tangent on and inside the G1 sides to that tolerance, and off
    /// the surface by at most the natural tangent's error ([`bilinear`]: 0.0038 mm).
    #[test]
    fn conditions_both_ways_with_uneven_curves_and_a_small_first_cell() {
        fn uneven(t: f64) -> f64 {
            (t + t * t) / 2.0
        }
        let g1 = [true, false, true, false];
        for (shear, qs, ps, speed, near) in [
            (
                0.0,
                &[0.0, 1.0][..],
                &[0.0, 1.0][..],
                uneven as fn(f64) -> f64,
                1e-5,
            ),
            (
                0.0,
                &[0.0, 0.01, 1.0][..],
                &[0.0, 0.01, 1.0][..],
                even as fn(f64) -> f64,
                1e-5,
            ),
            (
                5.0,
                &[0.0, 1.0][..],
                &[0.0, 1.0][..],
                uneven as fn(f64) -> f64,
                0.0038,
            ),
            (
                5.0,
                &[0.0, 0.01, 1.0][..],
                &[0.0, 0.01, 1.0][..],
                even as fn(f64) -> f64,
                0.0038,
            ),
        ] {
            let kn = bilinear(shear);
            let (us, vs) = known_curves(&kn, qs, ps, g1, speed);
            let s = built(us, vs);
            let (angles, far) = known_report(&s, &kn, g1);
            eprintln!("shear {shear}, curves {qs:?}: angles {angles:?}, distance {far:e}");
            assert!(
                angles.iter().all(|a| *a < 0.01) && far < near,
                "{angles:?} {far}"
            );
        }
    }

    /// Faces that meet at an angle at a corner where conditions sit both ways (#23840): the
    /// first u-curve against the plane z = 0, the first v-curve against a plane through the y
    /// axis tilted by `alpha` about it. 5° is refused, naming both curves and the angle, before
    /// either curve is named as leaving the other's face.
    ///
    /// Where 0.05° builds, the u-curve is fitted with the tilted face's field `(cos α, 0,
    /// sin α)` as its end derivative, and the v-curve with the plane's field `(0, 1, 0)`, which
    /// is the v-curve's own direction. So at the corner the surface's normal is
    /// `(cos α, 0, sin α) × (0, 1, 0)`, the tilted face's: it is off the plane by `α` there and
    /// off the tilted face by nothing. Along the u-curve the surface takes the plane's field,
    /// so it is off the plane only in the end span of the u-curve's fit, which the mesh graded
    /// toward the corner keeps short: measured 0.0456° at 0.01 % of the edge, 0.0129° at
    /// 0.1 %, 0.0027° at 0.5 %, 4e-5° at 2 %. Along the v-curve it takes the tilted face's
    /// field, so it is tangent to that face all along. The bounds are those values plus the
    /// fields' tolerance (0.006°, rounded up to 0.01°).
    #[test]
    fn faces_creased_at_a_corner_are_refused() {
        let net = |alpha: f64| {
            let (s, c) = det::sin_cos(alpha.to_radians());
            let plane = Given(|_: Vec3| FaceFrame {
                normal: v(0.0, 0.0, 1.0),
                outward: v(0.0, 1.0, 0.0),
                form: [0.0; 3],
            });
            let tilted = Given(move |_: Vec3| FaceFrame {
                normal: v(-s, 0.0, c),
                outward: v(c, 0.0, s),
                form: [0.0; 3],
            });
            let u0 = NetworkCurve {
                curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(plane) as Box<dyn CrossFace>,
                )),
            };
            let v0 = NetworkCurve {
                curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(tilted) as Box<dyn CrossFace>,
                )),
            };
            (
                vec![u0, line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0))],
                vec![v0, line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0))],
                (s, c),
            )
        };
        // Graded end spans accommodate both 0.05° and 0.5°; the geometric
        // one-degree face-compatibility limit still refuses the 5° corner.
        let (us, vs, (sa, ca)) = net(0.05);
        let s = built(us, vs);
        let (du, dv) = domain(&s);
        assert!(eval(&s, du[0], dv[0]).length() < 1e-9);
        assert!(eval(&s, du[1], dv[0]).distance(v(10.0, 0.0, 0.0)) < 1e-9);
        let fs = [
            0.0, 1e-4, 1e-3, 0.005, 0.01, 0.02, 0.05, 0.1, 0.25, 0.5, 1.0,
        ];
        let lerp1 = |r: [f64; 2], f: f64| r[0] + (r[1] - r[0]) * f;
        let off_u: Vec<f64> = fs
            .iter()
            .map(|f| normal_off(&s, lerp1(du, *f), dv[0], v(0.0, 0.0, 1.0)))
            .collect();
        let off_v: Vec<f64> = fs
            .iter()
            .map(|f| normal_off(&s, du[0], lerp1(dv, *f), v(-sa, 0.0, ca)))
            .collect();
        let corner = off_u.first().copied().unwrap_or(f64::NAN);
        assert!((corner - 0.05).abs() < 0.01, "{off_u:?}");
        assert!(off_u.iter().all(|a| *a < 0.05 + 0.01), "{off_u:?}");
        assert!(
            fs.iter().zip(&off_u).all(|(f, a)| *f < 0.005 || *a < 0.01),
            "{off_u:?}"
        );
        assert!(off_v.iter().all(|a| *a < 0.01), "{off_v:?}");
        // Grading confines the 0.5° slope error to a narrower end span.
        let (us, vs, _) = net(0.5);
        built(us, vs);
        let (us, vs, _) = net(5.0);
        let r = refused(us, vs);
        assert!(
            matches!(r, NetworkSurfaceRefusal::CreasedCorner { u, v, degrees }
                if u == u_id(0) && v == v_id(0) && (degrees - 5.0).abs() < 1e-6),
            "{r:?}"
        );
    }

    /// A crossing curve that leans out of a G1 face by less than the 1° that
    /// [`NetworkSurfaceRefusal::LeavesFace`] refuses (#23840): the first u-curve G1 against the
    /// plane z = 0, the first v-curve a straight line rising at `θ` from it. Its fit takes the
    /// face's tangent as end derivative, a slope error of `10 sin θ` per unit, which leaves
    /// `0.17 h · 10 sin θ` in the end span of width `h`. Equal spans stopped at
    /// 1/512 and refused 0.5°; graded end spans can narrow below that width, keeping
    /// the same 1e-5 mm tolerance. A kink away from the end is still refused.
    #[test]
    fn a_curve_leaning_out_of_a_face_is_fitted_by_grading() {
        let net = |theta: f64, kink: f64| {
            let rise = 10.0 * det::tan(theta.to_radians());
            let u0 = NetworkCurve {
                curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(Plane) as Box<dyn CrossFace>,
                )),
            };
            // straight, then bending up by `kink` per unit past 0.3
            let v0 = curve(move |t: f64| v(0.0, 10.0 * t, rise * t + kink * (t - 0.3).max(0.0)));
            let top = rise + 0.7 * kink;
            (
                vec![u0, line(v(0.0, 10.0, top), v(10.0, 10.0, 0.0))],
                vec![v0, line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0))],
            )
        };
        let (us, vs) = net(0.05, 0.0);
        built(us, vs);
        // At 0.5°, h < tol / (LEAN_PEAK * 10 tan(0.5°)) suffices:
        // about 5.7e-4 for tol = 1e-5, attainable by graded end spans.
        for theta in [0.2, 0.5, 0.9] {
            let (us, vs) = net(theta, 0.0);
            built(us, vs);
        }
        let (us, vs) = net(0.0, 6.0);
        let r = refused(us, vs);
        assert!(
            matches!(r, NetworkSurfaceRefusal::NotFitted { what: Fitted::Curve(id), .. } if id == v_id(0)),
            "{r:?}"
        );
    }

    /// Networks that can't be built are refused, naming the curves; none panics.
    #[test]
    fn bad_networks_are_refused() {
        let l = |a: [f64; 3], b: [f64; 3]| line(Vec3::from(a), Vec3::from(b));
        let miss = refused(
            vec![
                l([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                l([0.0, 5.0, 0.0], [10.0, 5.0, 0.0]),
            ],
            vec![
                l([0.0, 0.0, 0.0], [0.0, 5.0, 0.0]),
                l([10.0, 0.0, 1.0], [10.0, 5.0, 1.0]),
            ],
        );
        assert!(
            matches!(miss, NetworkSurfaceRefusal::Miss { a, b, .. }
                if (a == u_id(0) || a == u_id(1)) && b == v_id(1)),
            "{miss:?}"
        );
        assert!(!matches!(
            network_surface(
                &Kernel::default(),
                vec![l([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])],
                vec![],
                TOL
            ),
            Ok(Ok(_))
        ));
        assert!(!matches!(
            network_surface(&Kernel::default(), vec![], vec![], TOL),
            Ok(Ok(_))
        ));
        let circle = curve(|t: f64| {
            let p = v(det::cos(6.3 * t), det::sin(6.3 * t), 0.0);
            if t >= 1.0 {
                v(1.0, 0.0, 0.0)
            } else {
                p
            }
        });
        assert_eq!(
            refused(vec![circle, l([0.0, 0.0, 1.0], [1.0, 0.0, 1.0])], vec![]),
            NetworkSurfaceRefusal::ClosedAndOpen {
                closed: u_id(0),
                open: u_id(1)
            }
        );
        assert_eq!(
            refused(
                vec![l([0.0; 3], [0.0; 3]), l([0.0, 0.0, 1.0], [1.0, 0.0, 1.0])],
                vec![]
            ),
            NetworkSurfaceRefusal::NoLength { curve: u_id(0) }
        );
        let nan = network_surface(
            &Kernel::default(),
            vec![
                l([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
                l([0.0, 0.0, 1.0], [1.0, 0.0, 1.0]),
            ],
            vec![],
            TOL,
        );
        assert!(!matches!(nan, Ok(Ok(_))));
        // A parabola crossing a line twice.
        let wave = curve(|t: f64| v(10.0 * t, 4.0 * det::powi(2.0 * t - 1.0, 2) - 1.0, 0.0));
        let twice = refused(
            vec![
                l([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                l([0.0, 5.0, 0.0], [10.0, 5.0, 0.0]),
            ],
            vec![l([0.0, 0.0, 0.0], [0.0, 5.0, 0.0]), wave],
        );
        assert!(
            matches!(twice, NetworkSurfaceRefusal::CrossTwice { .. }),
            "{twice:?}"
        );
        // One cross curve at the start of one section and the end of the other (#24164): the
        // sections can't be lined up through it (their mean crossing, 0.5, would place the cross
        // curve at their middles), so it is refused, naming the cross curve. Built, it ran
        // across the patch from corner to corner, not along it: with the first section bowed
        // (y = -2 sin(pi t)) the surface missed the arched cross curve by 0.63 mm.
        for first in [
            l([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
            curve(|t: f64| v(10.0 * t, -2.0 * det::sin(std::f64::consts::PI * t), 0.0)),
        ] {
            let opposite = refused(
                vec![first, l([-10.0, 10.0, 0.0], [0.0, 10.0, 0.0])],
                vec![curve(|t: f64| {
                    v(0.0, 10.0 * t, 3.0 * det::sin(std::f64::consts::PI * t))
                })],
            );
            assert_eq!(
                opposite,
                NetworkSurfaceRefusal::CrossOppositeEnds { curve: v_id(0) }
            );
        }
        // Crossings at the same end of both sections, or partway along both, still build, and
        // the surface runs through the (arched) cross curve's top.
        let arch =
            |x: f64| curve(move |t: f64| v(x, 10.0 * t, 3.0 * det::sin(std::f64::consts::PI * t)));
        for x in [0.0, 4.0] {
            let s = built(
                vec![
                    l([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                    l([0.0, 10.0, 0.0], [10.0, 10.0, 0.0]),
                ],
                vec![arch(x)],
            );
            let top = v(x, 5.0, 3.0);
            let d = grid(&s, 60)
                .iter()
                .map(|q| q.distance(top))
                .fold(f64::INFINITY, f64::min);
            assert!(
                d < 0.3,
                "cross curve at x = {x}: its top is {d} from the surface"
            );
        }
        // G2 on both directions: the corners of G2 both ways are not built yet.
        let cond = |a: [f64; 3], b: [f64; 3]| {
            let (a, b) = (Vec3::from(a), Vec3::from(b));
            NetworkCurve {
                curve: Box::new(F(move |t: f64| lerp(a, b, t))),
                condition: Some(Condition::new(
                    Continuity::G2,
                    Box::new(Plane) as Box<dyn CrossFace>,
                )),
            }
        };
        let both = refused(
            vec![
                cond([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                l([0.0, 5.0, 0.0], [10.0, 5.0, 0.0]),
            ],
            vec![
                cond([0.0, 0.0, 0.0], [0.0, 5.0, 0.0]),
                l([10.0, 0.0, 0.0], [10.0, 5.0, 0.0]),
            ],
        );
        assert_eq!(both, NetworkSurfaceRefusal::CurvatureBothWays);
        let bad_tol = network_surface(
            &Kernel::default(),
            vec![
                l([0.0; 3], [1.0, 0.0, 0.0]),
                l([0.0, 1.0, 0.0], [1.0, 1.0, 0.0]),
            ],
            vec![],
            Tolerances {
                cross: f64::NAN,
                fit: 1.0,
            },
        );
        assert!(bad_tol.is_err());
    }

    /// The G2 check does not depend on the tangent strength (#24168 review). A Coons patch whose
    /// crossing curves are straight lines leaning `θ` out of the plane z = 0, at a G2 edge on that
    /// plane: their normal curvature is 0 and so is the plane's, so the network builds at
    /// strength 1. At strength `σ` their placement's end slope is `σ` secants and its second
    /// derivative at the end is `4 (1 − σ)` secants per unit, so the curve's acceleration along
    /// itself is no longer 0, and its part along the plane's normal, `sin θ s'' / s'²` per
    /// length, read as normal curvature, reached `4 sin θ (1 − σ) / (σ² L)`: 0.0063 per mm at
    /// θ = 0.01°, σ = 0.1, past the check's 0.02 / 14.2 mm. The check reads the curve on its
    /// strength-1 placement, so every lean that builds at strength 1 builds at every strength.
    #[test]
    fn the_g2_check_does_not_depend_on_the_strength() {
        for theta in [0.01, 0.05, 0.1] {
            let h = 10.0 * det::tan(f64::to_radians(theta));
            for sigma in [1.0, 0.5, 0.25, 0.1] {
                let edge = strong(
                    NetworkCurve {
                        curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                        condition: Some(Condition::new(
                            Continuity::G2,
                            Box::new(Plane) as Box<dyn CrossFace>,
                        )),
                    },
                    sigma,
                );
                let r = network_surface(
                    &Kernel::default(),
                    vec![edge, line(v(0.0, 10.0, h), v(10.0, 10.0, h))],
                    vec![
                        line(v(0.0, 0.0, 0.0), v(0.0, 10.0, h)),
                        line(v(10.0, 0.0, 0.0), v(10.0, 10.0, h)),
                    ],
                    TOL,
                )
                .unwrap();
                assert!(r.is_ok(), "θ = {theta}°, σ = {sigma}: {r:?}");
            }
        }
    }

    /// A G1 edge on the plane z = 0 at `y` (the face on the side away from `toward`, outward
    /// toward it along y), at the tangent strength `strength` (#24168).
    fn plane_edge<'a>(y: f64, toward: f64, strength: f64) -> NetworkCurve<'a> {
        let out = if toward > y { 1.0 } else { -1.0 };
        strong(
            NetworkCurve {
                curve: Box::new(F(move |t: f64| v(10.0 * t, y, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(Given(move |_: Vec3| FaceFrame {
                        normal: v(0.0, 0.0, 1.0),
                        outward: v(0.0, out, 0.0),
                        form: [0.0; 3],
                    })) as Box<dyn CrossFace>,
                )),
            },
            strength,
        )
    }

    /// The least of `S_v·D̂` over a grid (21 along, 801 across), `D` the step from `v = 0` to
    /// `v = 1` at each `u`, from the surface's exact derivatives.
    fn least_along_step(s: &Surface) -> f64 {
        let (du, dv) = domain(s);
        let mut least = f64::INFINITY;
        for i in 0..=20 {
            let u = du[0] + (du[1] - du[0]) * f64::from(i) / 20.0;
            let step = unit(eval(s, u, dv[1]) - eval(s, u, dv[0])).unwrap();
            for j in 0..=800 {
                let w = dv[0] + (dv[1] - dv[0]) * f64::from(j) / 800.0;
                least = least.min(partials_v(s, u, w).1.dot(step));
            }
        }
        least
    }

    /// The least of `|S_u × S_v| / |S_u|` (the part of `S_v` square to the curves) over a grid
    /// (21 along, 801 across), from the surface's exact derivatives, and whether the normal
    /// turns by less than 90° between neighbouring points across (it does not reverse).
    fn least_normal(s: &Surface) -> (f64, bool) {
        let (du, dv) = domain(s);
        let (mut least, mut steady) = (f64::INFINITY, true);
        for i in 0..=20 {
            let u = du[0] + (du[1] - du[0]) * f64::from(i) / 20.0;
            let mut last: Option<Vec3> = None;
            for j in 0..=800 {
                let w = dv[0] + (dv[1] - dv[0]) * f64::from(j) / 800.0;
                let (su, sv, _) = partials_v(s, u, w);
                let n = su.cross(sv);
                least = least.min(n.length() / su.length());
                steady &= last.is_none_or(|m| m.dot(n) > 0.0);
                last = Some(n);
            }
        }
        (least, steady)
    }

    /// The least length of `p0 + w (p1 − p0)` over `w` in `[0, 1]`: the least `|S_v|` of a
    /// quadratic section whose derivative runs from `p0` to `p1`.
    fn least_on_segment(p0: Vec3, p1: Vec3) -> f64 {
        let e = p1 - p0;
        let w = (-p0.dot(e) / e.length_squared()).clamp(0.0, 1.0);
        (p0 + e * w).length()
    }

    /// The strength and the largest that fits of a fold refusal on `curve`.
    fn folds(r: NetworkSurfaceRefusal, curve: CurveId) -> (f64, f64) {
        match r {
            NetworkSurfaceRefusal::StrengthFolds {
                curve: c,
                strength,
                largest,
            } if c == curve => (strength, largest),
            other => panic!("not a fold of {curve:?}: {other:?}"),
        }
    }

    /// A strength that would fold a loft is refused (#24168 review). The edge on the plane
    /// z = 0 at y = 0 and the far line at y = 10 in that plane: the natural tangent is the step
    /// `D = (0, 10, 0)` itself, so the section is `y(v) = 10 (σ v + (1 − σ) v²)` with
    /// `y'(v) = 10 (σ + 2 (1 − σ) v)`, least at the far line, `10 (2 − σ)`, and `S_v` runs
    /// along y, square to `S_u`. At 1.9 it is 1: the loft builds and `S_v·D̂` is at least 1
    /// (lines and a constant field are exact in the fit: to 1e-6). At 2 it is 0 at the far line
    /// and at 3 it is 0 at `v = ¾` (the surface runs 1.25 mm past the line and back over
    /// itself): the normal vanishes, both are refused, and the largest strength that fits is 2,
    /// less the field's tolerance (1e-4 of `σ |D|` in `|S_v|`, so within 2e-3 below 2). At 2.5
    /// it is 0 at `v = 5/6`, on no corner of the check's cells (multiples of 2^-6 of a patch),
    /// where `S_v` is within the tolerance (2.5e-3) only in a band 1.7e-4 wide: the normal turns over
    /// across it, which refuses it too ([`folds_across`]).
    #[test]
    fn a_strength_that_would_fold_a_loft_is_refused() {
        let loft = |sigma: f64| {
            (
                vec![
                    plane_edge(0.0, 10.0, sigma),
                    line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
                ],
                vec![],
            )
        };
        let (us, vs) = loft(1.9);
        let least = least_along_step(&built(us, vs));
        eprintln!("σ = 1.9: S_v·D̂ at least {least}");
        assert!((least - 1.0).abs() < 1e-6, "{least}");
        for sigma in [2.0, 2.5, 3.0] {
            let (us, vs) = loft(sigma);
            let (strength, largest) = folds(refused(us, vs), u_id(0));
            eprintln!("σ = {sigma}: refused, the largest that fits {largest}");
            assert!(
                strength == sigma && largest < 2.0 && largest > 2.0 - 2e-3,
                "{largest}"
            );
        }
    }

    /// A section that runs past its neighbour and comes back builds (#24168 review): the far
    /// line at the angle `φ` above the plane, at `(y, z) = (10, h)` with `h = 10 tan φ`, so
    /// `D = (0, 10, h)`. The natural tangent is `L = |D|` along +y, and the section's derivative
    /// `S_v = σ L ŷ (1 − 2v) + 2 D v` runs along the segment from `(σ L, 0)` to `(20 − σ L, 2h)`
    /// in `(y, z)`. Past `σ = 2 / cos φ` (2.0076 at 5°, 2.3094 at 30°) its part along `D` turns
    /// negative before the far line, which the old check refused. The segment misses 0, so
    /// `S_v` never vanishes, and `S_u = 10 x̂` is square to it: the surface is regular, with
    /// `|S_u × S_v| / |S_u|` at least the segment's distance from 0 (1.659 at 5° and 2.1, 1.309
    /// at 5° and 3, 7.903 at 30° and 3, mm per unit). The built surface follows that to the
    /// grid's step (lines and a constant field are exact in the fit), and its normal does not
    /// reverse. At 30° and 3 the normal at the far line points against the normal at the edge
    /// (`S_v·ŷ = 20 − σ L < 0` there): it turns past 90°, which is no fold. At 5° and 2 the
    /// section stops short of an overhang and its least `S_v·D̂` is `L (2 − 2 cos φ)`.
    #[test]
    fn a_section_that_overhangs_its_neighbour_builds() {
        let loft = |degrees: f64, sigma: f64| {
            let h = 10.0 * det::tan(f64::to_radians(degrees));
            built(
                vec![
                    plane_edge(0.0, 10.0, sigma),
                    line(v(0.0, 10.0, h), v(10.0, 10.0, h)),
                ],
                vec![],
            )
        };
        let h = 10.0 * det::tan(f64::to_radians(5.0));
        let len = (100.0 + h * h).sqrt();
        let least = least_along_step(&loft(5.0, 2.0));
        let want = len * (2.0 - 2.0 * 10.0 / len);
        eprintln!("5°, σ = 2: S_v·D̂ at least {least} (want {want})");
        assert!((least - want).abs() < 1e-6, "{least} vs {want}");
        for (degrees, sigma) in [(5.0, 2.1), (5.0, 3.0), (30.0, 3.0)] {
            let h = 10.0 * det::tan(f64::to_radians(degrees));
            let l = (100.0 + h * h).sqrt();
            let want = least_on_segment(v(0.0, sigma * l, 0.0), v(0.0, 20.0 - sigma * l, 2.0 * h));
            let s = loft(degrees, sigma);
            let (least, steady) = least_normal(&s);
            eprintln!(
                "{degrees}°, σ = {sigma}: |S_u × S_v| / |S_u| at least {least} (want {want})"
            );
            assert!(
                least > want * (1.0 - 1e-6) && least < want + 1e-3 && steady,
                "{degrees}°, σ = {sigma}: {least} vs {want}"
            );
            if degrees == 30.0 {
                let (du, dv) = domain(&s);
                let normal = |w: f64| {
                    let (su, sv, _) = partials_v(&s, du[0], w);
                    su.cross(sv)
                };
                assert!(normal(dv[0]).dot(normal(dv[1])) < 0.0, "turns past 90°");
            }
        }
    }

    /// Two conditioned ends and three curves (#24168 review), all in the plane z = 0 with the
    /// natural tangents along the steps. Both ends: the section is the cubic Hermite with end
    /// slopes `σ₀` and `σ₁` steps, increasing for both in `[0, 3]` but `3` and `3`, where its
    /// slope is `30 (1 − 2v)²`, 0 at the midline: refused, the largest strength that fits on
    /// the first curve just below 3 with the other at 3; 3 with 2.9 builds. Three curves at
    /// y = 0, 5, 10: the operator is the cubic through the three with slope `10 σ` at the edge,
    /// `y(v) = 10 v + 20 (σ − 1) v (v − ½)(v − 1)`, whose slope `10 − 5 (σ − 1)` at the inner
    /// curve (the end segment's other end) is 0 at 3: refused, largest just below 3; 2.9 builds
    /// with the slope at least 0.5 mm per unit there.
    #[test]
    fn both_ends_and_three_curves_fold_at_three() {
        let both = |a: f64, b: f64| vec![plane_edge(0.0, 10.0, a), plane_edge(10.0, 0.0, b)];
        let (_, largest) = folds(refused(both(3.0, 3.0), vec![]), u_id(0));
        eprintln!("both ends at 3: the largest that fits {largest}");
        assert!(largest < 3.0 && largest > 3.0 - 3e-3, "{largest}");
        let least = least_along_step(&built(both(3.0, 2.9), vec![]));
        assert!(least > 0.0, "3 and 2.9: {least}");
        let three = |sigma: f64| {
            vec![
                plane_edge(0.0, 10.0, sigma),
                line(v(0.0, 5.0, 0.0), v(10.0, 5.0, 0.0)),
                line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
            ]
        };
        let (_, largest) = folds(refused(three(3.0), vec![]), u_id(0));
        eprintln!("three curves at 3: the largest that fits {largest}");
        assert!(largest < 3.0 && largest > 3.0 - 3e-3, "{largest}");
        let least = least_along_step(&built(three(2.9), vec![]));
        eprintln!("three curves at 2.9: S_v·D̂ at least {least}");
        assert!((least - 0.5).abs() < 1e-6, "{least}");
    }

    /// With crossing curves the surface is not the operator (#24168 review): a Coons patch
    /// whose crossing lines run along the step, in the plane z = 0, at strength 3. The field is
    /// constant, so between crossings the operator carries nothing the crossings do not, and
    /// every section is the crossing lines' placement, the Hermite map of end slopes 3 and 1:
    /// slope `10 (3 − 8v + 6v²)`, least `10/3` at `v = 2/3`. It builds. Two conditioned edges
    /// at 3 put both ends of each crossing line's map at 3: it stands still at the middle
    /// ([`Monotone::with_end_factors`]), so `S_v = 0` there: refused naming the first edge.
    /// Strength 1's lines run at 10 per unit, so between the two surfaces ([`check_folds`])
    /// `S_v` at the middle is `10 (1 − τ)` and comes within the field's tolerance (1e-4 of
    /// `σ |D| = 30`, 3e-3) at `τ = 1 − 3e-4`: the largest strength that fits, `1 + 2τ`, is
    /// 6e-4 below 3, within 3e-3.
    #[test]
    fn crossing_curves_carry_the_section_past_the_operator() {
        let sides = || {
            vec![
                line(v(0.0, 0.0, 0.0), v(0.0, 10.0, 0.0)),
                line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0)),
            ]
        };
        let s = built(
            vec![
                plane_edge(0.0, 10.0, 3.0),
                line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
            ],
            sides(),
        );
        let least = least_along_step(&s);
        eprintln!("coons at 3: S_v·D̂ at least {least} (want {})", 10.0 / 3.0);
        assert!((least - 10.0 / 3.0).abs() < 1e-3, "{least}");
        let r = refused(
            vec![plane_edge(0.0, 10.0, 3.0), plane_edge(10.0, 0.0, 3.0)],
            sides(),
        );
        let (strength, largest) = folds(r, u_id(0));
        eprintln!("coons at 3 and 3: refused, the largest that fits {largest}");
        assert!(
            strength == 3.0 && largest < MAX_STRENGTH && largest > MAX_STRENGTH - 3e-3,
            "{largest}"
        );
    }

    /// Crossing curves whose ends were moved onto their crossings (#24168 review): the two G1
    /// edges of [`crossing_curves_carry_the_section_past_the_operator`] at 3 and 3, but the
    /// crossing lines run from y = 0.008 to 9.992, inside a crossing tolerance of 0.01. Each
    /// crossing is the gap's mid-point, so each line is moved by −0.004 along y at its first
    /// crossing and +0.004 at its last, the move spread linearly: 0.008 per unit of the network
    /// parameter. The placement stands still at the middle as before, so there the lines'
    /// derivative is that move alone, `S_v = 0.008 ŷ` (lines, a cubic placement and a linear
    /// move are exact in the fit), square to `S_u = 10 x̂`. That is above the field's tolerance
    /// (1e-4 of `σ |D| = 30`, 3e-3): the surface is regular and builds, `|S_u × S_v| / |S_u|`
    /// least at that midline, 0.008. With exact crossings it stands still and is refused.
    #[test]
    fn crossing_curves_moved_onto_their_crossings_keep_moving_at_three() {
        let tol = Tolerances {
            cross: 0.01,
            fit: 1e-5,
        };
        let us = vec![plane_edge(0.0, 10.0, 3.0), plane_edge(10.0, 0.0, 3.0)];
        let vs = vec![
            line(v(0.0, 0.008, 0.0), v(0.0, 9.992, 0.0)),
            line(v(10.0, 0.008, 0.0), v(10.0, 9.992, 0.0)),
        ];
        let s = network_surface(&Kernel::default(), us, vs, tol)
            .unwrap()
            .unwrap();
        let s = s.nurb.as_ref().unwrap().clone();
        let (least, steady) = least_normal(&s);
        eprintln!("moved crossings at 3 and 3: |S_u × S_v| / |S_u| at least {least}");
        assert!((least - 0.008).abs() < 1e-6 && steady, "{least}");
    }

    /// A fold past the first neighbour (#24168 review): three lines in the plane z = 0 at y = 0,
    /// 2.5 and 10, the G1 edge at y = 0. Their parameters are 0, ¼ and 1 (chord lengths), and
    /// the operator is the cubic through the three with slope `10 σ` at the edge (the step to
    /// the neighbour, 2.5 over ¼, times σ): `y(v) = 10 v + 40 (σ − 1) v (v − ¼)(v − 1)`, with
    /// slope `10 + 40 (σ − 1)(3v² − 5v/2 + ¼)`, least at `v = 5/12`: `10 − 65 (σ − 1) / 6`.
    /// That is 0 at `σ = 25/13` (1.9231), past the end segment `[0, ¼]`, where at 2 the slope
    /// is at least 2.5 (at `v = ¼`). At 2 it is −5/6 at `v = 5/12`: the surface folds back,
    /// refused, the largest strength that fits 25/13 less the field's tolerance (1e-4 of
    /// `σ |D| = 20`, 2e-3, in the slope: 1.8e-4 in σ), so within 1e-3 below 25/13. At 1.9 the
    /// least slope is 0.25, at `v = 5/12`; the grid's nearest across is 1/1600 off it, where
    /// the slope (third derivative 216) is at most 5e-5 higher.
    #[test]
    fn a_fold_past_the_first_neighbour_is_refused() {
        let loft = |sigma: f64| {
            vec![
                plane_edge(0.0, 10.0, sigma),
                line(v(0.0, 2.5, 0.0), v(10.0, 2.5, 0.0)),
                line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
            ]
        };
        let (strength, largest) = folds(refused(loft(2.0), vec![]), u_id(0));
        let fold = 25.0 / 13.0;
        eprintln!("three uneven lines at 2: refused, the largest that fits {largest}");
        assert!(
            strength == 2.0 && largest < fold && largest > fold - 1e-3,
            "{largest}"
        );
        let least = least_along_step(&built(loft(1.9), vec![]));
        eprintln!("three uneven lines at 1.9: S_v·D̂ at least {least}");
        assert!(least > 0.25 && least < 0.25 + 1e-4, "{least}");
    }

    /// The fold check's work is bounded and cancellable (#24168 review). A cancelled kernel stops
    /// the construction as a cancel, not a refusal. Strength 1 takes no fold check, but the fit
    /// of each direction polls the cancel token before its first fit and each round after
    /// (#24604: its rounds refine the spans where it misses, a count that depends on the
    /// network), so strength 1 stops as a cancel too; it built here before the fit polled. With
    /// no cells beyond one per patch, the fold of
    /// [`a_strength_that_would_fold_a_loft_is_refused`] at 3 cannot be quartered down to: it is
    /// refused as not proved, naming nothing it did not show (largest 1), not built and not
    /// called a fold.
    #[test]
    fn the_fold_check_is_bounded_and_cancellable() {
        let loft = |sigma: f64| {
            vec![
                plane_edge(0.0, 10.0, sigma),
                line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0)),
            ]
        };
        let mut k = Kernel::default();
        let token = CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        for sigma in [3.0, 1.0] {
            let r = network_surface(&k, loft(sigma), vec![], TOL);
            assert!(
                r.as_ref().is_err_and(SolidError::is_cancelled),
                "σ = {sigma}: {r:?}"
            );
        }
        assert!(matches!(
            network_surface(&Kernel::default(), loft(1.0), vec![], TOL),
            Ok(Ok(_))
        ));
        let r = surface_within(&Kernel::default(), loft(3.0), vec![], TOL, 0).unwrap();
        assert!(
            matches!(
                r,
                Err(NetworkSurfaceRefusal::StrengthNotProved { curve, strength, largest })
                    if curve == u_id(0) && strength == 3.0 && largest == 1.0
            ),
            "{r:?}"
        );
    }

    /// A strength on the far curve (#24168 review): the near line at `(y, z) = (0, 5)` and the
    /// G1 edge at y = 10 on the plane z = 0, its face beyond (outward −y). At the far end the
    /// natural tangent runs into the face, `L = |D|` along +y with `D = (0, 10, −5)`, so `S_v`
    /// along the edge is `σ L` along +y, exact (lines and a constant field). Along the step
    /// `α = σ 10 / L`, 2.68 at 3: past 2 the section starts back from the near line before it
    /// turns to the edge, an overhang. Its derivative runs from `2D − σ L ŷ` at the near line to
    /// `σ L ŷ` at the edge, a segment that misses 0, so the surface is regular: at 3,
    /// `|S_u × S_v| / |S_u|` is at least that segment's distance from 0, 6.97 mm per unit, and
    /// it builds (the old check refused it).
    #[test]
    fn a_strength_on_the_far_curve() {
        let loft = |sigma: f64| {
            vec![
                line(v(0.0, 0.0, 5.0), v(10.0, 0.0, 5.0)),
                plane_edge(10.0, 0.0, sigma),
            ]
        };
        let l = 125.0_f64.sqrt();
        for sigma in [0.5, 2.0, 3.0] {
            let s = built(loft(sigma), vec![]);
            let (du, dv) = domain(&s);
            for k in 0..=10 {
                let u = du[0] + (du[1] - du[0]) * f64::from(k) / 10.0;
                let d = partials_v(&s, u, dv[1]).1;
                let want = v(0.0, sigma * l, 0.0);
                assert!(d.distance(want) < 1e-9, "σ = {sigma}, u = {u}: {d:?}");
            }
        }
        let want = least_on_segment(v(0.0, 20.0 - 3.0 * l, -10.0), v(0.0, 3.0 * l, 0.0));
        let (least, steady) = least_normal(&built(loft(3.0), vec![]));
        eprintln!("far curve at 3: |S_u × S_v| / |S_u| at least {least} (want {want})");
        assert!(
            least > want * (1.0 - 1e-6) && least < want + 1e-3 && steady,
            "{least} vs {want}"
        );
    }

    /// One conditioned curve, crossed at the start of each crossing curve (#24168 review): the
    /// edge on the plane z = 0, the crossing lines in that plane, one along +y and one leaning
    /// 2 mm along x over its 10 mm (tangent to the face, so the field changes along the edge). With no
    /// neighbouring curve the natural tangent is 0, so the field is the crossing lines'
    /// derivatives carried along the edge, and each is `σ` times its strength-1 value (its
    /// placement's end slope is `σ` secants): the field is `σ` times strength 1's, at the
    /// crossings and between them (to 1e-9 of its size).
    #[test]
    fn a_strength_on_a_single_conditioned_curve() {
        let net = |sigma: f64| {
            built(
                vec![plane_edge(0.0, 10.0, sigma)],
                vec![
                    line(v(0.0, 0.0, 0.0), v(0.0, 10.0, 0.0)),
                    line(v(10.0, 0.0, 0.0), v(12.0, 10.0, 0.0)),
                ],
            )
        };
        let one = net(1.0);
        let (du, dv) = domain(&one);
        for sigma in [0.5, 2.0, 3.0] {
            let s = net(sigma);
            let mut worst = 0.0f64;
            for k in 0..=20 {
                let u = du[0] + (du[1] - du[0]) * f64::from(k) / 20.0;
                let (d, d1) = (partials_v(&s, u, dv[0]).1, partials_v(&one, u, dv[0]).1);
                worst = worst.max(d.distance(d1 * sigma) / (sigma * d1.length()));
            }
            eprintln!("single curve, σ = {sigma}: off σ times strength 1's by {worst:e}");
            assert!(worst < 1e-9, "σ = {sigma}: {worst:e}");
        }
    }

    /// The parameter in `[lo, hi]` at which `f`, increasing there, reaches `target` (bisection).
    fn where_reaches(lo: f64, hi: f64, target: f64, f: impl Fn(f64) -> f64) -> f64 {
        let (mut lo, mut hi) = (lo, hi);
        for _ in 0..80 {
            let mid = (lo + hi) / 2.0;
            if f(mid) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }

    /// The knot of `knots` nearest `x`.
    fn knot_near(knots: &[f64], x: f64) -> f64 {
        knots
            .iter()
            .copied()
            .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
            .unwrap()
    }

    /// Across a knot of the surface (the u-knot `u` with `across_u`, else the v-knot `w`): the
    /// angle (degrees) between the normals of the two polynomial pieces that meet there, and how
    /// far apart their second derivatives across the knot are (mm per unit²), from the exact
    /// derivatives of each piece. A simple knot of the cubic surface gives 0 and 0 (it is C2
    /// there); a double knot would leave it C1, the normals equal and the second derivatives
    /// apart.
    fn jump(s: &Surface, u: f64, w: f64, across_u: bool) -> (f64, f64) {
        let piece = |side: Side| {
            let (a, b) = if across_u {
                (side, Side::Left)
            } else {
                (Side::Left, side)
            };
            let d = s.derivs(u, w, a, b, false, 2, 2).unwrap();
            let second = if across_u { d[2][0] } else { d[0][2] };
            (d[1][0].cross(d[0][1]), second)
        };
        let ((n0, s0), (n1, s1)) = (piece(Side::Left), piece(Side::Right));
        let sin = n0.cross(n1).length() / (n0.length() * n1.length());
        (det::asin(sin.min(1.0)).to_degrees(), s0.distance(s1))
    }

    /// How far a surface iso-line `at(t)` is from the curve `c` ([`dist_to`]), `t` running over
    /// the surface's knots `knots` in that direction: the largest at the quarter points and the
    /// midpoint of each span, where its fit is checked ([`SAMPLES`]), and the largest at 400 even
    /// steps. The fit checks the distance to the placed curve's point at the same parameter,
    /// which is at least the distance to the curve.
    ///
    /// A fit within the tolerance at those samples can be further off between them: the check
    /// is sampled, not a bound. The tests allow `16/9` of the tolerance between samples, the
    /// factor for an error of the cubic Hermite's shape `f⁗ h⁴ s² (1 − s)² / 24` seen at the
    /// quarter points alone (`(3/16)²` of the peak's scale there, `(1/4)²` at the middle).
    fn iso_off(knots: &[f64], at: impl Fn(f64) -> Vec3, c: &dyn Fn(f64) -> Vec3) -> [f64; 2] {
        let off = |t: f64| dist_to(at(t), c);
        let samples = knots
            .windows(2)
            .filter(|k| k[1] > k[0])
            .flat_map(|k| SAMPLES.map(|q| k[0] + (k[1] - k[0]) * q))
            .map(off)
            .fold(0.0, f64::max);
        let (lo, hi) = (knots[0], knots[knots.len() - 1]);
        let dense = (0..=400)
            .map(|k| off(lo + (hi - lo) * f64::from(k) / 400.0))
            .fold(0.0, f64::max);
        [samples, dense]
    }

    /// The number of spans of a knot vector (its distinct values less one).
    fn spans(knots: &[f64]) -> usize {
        knots.windows(2).filter(|k| k[1] > k[0]).count()
    }

    /// The largest of each of a list of [`iso_off`]s.
    fn worst_of(offs: &[[f64; 2]]) -> [f64; 2] {
        offs.iter()
            .fold([0.0f64; 2], |w, o| [w[0].max(o[0]), w[1].max(o[1])])
    }

    /// G2 with three nodes on each crossing curve and a strength (#24168 review): the cylinder
    /// of radius 10 of [`g2_with_a_tangent_strength_keeps_the_face_curvature`], three u-curves
    /// (the G2 edge, a line at 0.6 rad and the far line at 1.2 rad) and two arcs of the cylinder
    /// through them, at strengths 0.5, 0.75, 1.25, 1.5 and 2.
    ///
    /// Each arc is placed through three nodes, and the strength sets the speed at its first.
    /// Scaling the end cubic's slope left the placement C1 at the inner node with a jump of
    /// `4 (σ − 1)` per unit² in its second derivative, 48 |σ − 1| mm per unit² on the 12 mm arc,
    /// along the arc's tangent. The fit compares the placed curve point by point, so a cubic
    /// spline with a simple knot there missed it by about the jump times `h² / 8`: 1.15e-5 mm at
    /// σ = 0.5 and 1.5, and 2.3e-5 mm at 2, with 512 spans, past the 1e-5 mm tolerance, so these
    /// were refused as not fitted (at 0.75 and 1.25 the fit needed 289 spans). The end interval
    /// now runs its strength-1 cubic at another speed ([`Monotone::with_end_factors`]), as
    /// smooth at the inner node as at strength 1. Every case builds (25 to 30 spans across). The
    /// curves lie on the surface within the tolerance at the fit's samples and within `16/9` of
    /// it between them ([`iso_off`]). The surface leaves
    /// the face tangent to it within 0.01° (the field's tolerance, as at strength 1), with the
    /// face's normal curvature `−1/r` within 1e-6 relative. Across the line at 0.6 rad the
    /// surface's pieces meet with the same normal and the same second derivative ([`jump`]):
    /// the surface stays C2 there.
    #[test]
    fn g2_with_three_nodes_and_a_strength() {
        let r = 10.0;
        let at = |a: f64, x: f64| {
            let (sn, cs) = det::sin_cos(a);
            v(x, r * cs, r * sn)
        };
        let arc_at = move |x: f64| {
            move |t: f64| {
                let (sn, cs) = det::sin_cos(1.2 * t);
                v(x, r * cs, r * sn)
            }
        };
        let line_at = move |a: f64| move |t: f64| lerp(at(a, 0.0), at(a, 10.0), t);
        for sigma in [0.5, 0.75, 1.25, 1.5, 2.0] {
            let edge = strong(
                NetworkCurve {
                    curve: Box::new(F(move |t: f64| v(10.0 * t, r, 0.0))),
                    condition: Some(Condition::new(
                        Continuity::G2,
                        Box::new(Cylinder(r)) as Box<dyn CrossFace>,
                    )),
                },
                sigma,
            );
            let s = built(
                vec![
                    edge,
                    line(at(0.6, 0.0), at(0.6, 10.0)),
                    line(at(1.2, 0.0), at(1.2, 10.0)),
                ],
                vec![curve(arc_at(0.0)), curve(arc_at(10.0))],
            );
            let (du, dv) = domain(&s);
            let along = |f: f64| du[0] + (du[1] - du[0]) * f;
            let mut worst = 0.0f64;
            for k in 0..=8 {
                let u = along(f64::from(k) / 8.0);
                let (su, d1, d2) = partials_v(&s, u, dv[0]);
                let n = unit(su.cross(d1)).unwrap();
                worst = worst.max((d2.dot(n).abs() / d1.length_squared() - 1.0 / r).abs() * r);
            }
            // the curves: the arcs along u = du0 and du1, the lines along w = 0, w(0.6) and 1
            let w6 = where_reaches(dv[0], dv[1], 0.6, |w| {
                let p = eval(&s, du[0], w);
                det::atan2(p.z, p.y)
            });
            let (ku, kv) = (s.u_knots(), s.v_knots());
            let off = worst_of(&[
                iso_off(kv, |w| eval(&s, du[0], w), &arc_at(0.0)),
                iso_off(kv, |w| eval(&s, du[1], w), &arc_at(10.0)),
                iso_off(ku, |u| eval(&s, u, dv[0]), &line_at(0.0)),
                iso_off(ku, |u| eval(&s, u, w6), &line_at(0.6)),
                iso_off(ku, |u| eval(&s, u, dv[1]), &line_at(1.2)),
            ]);
            // tangency along the edge, and the pieces across the inner line
            let knot = knot_near(kv, w6);
            let (mut tangent, mut normal_jump, mut second_jump) = (0.0f64, 0.0f64, 0.0f64);
            for k in 0..=40 {
                let u = along(f64::from(k) / 40.0);
                tangent = tangent.max(normal_off(&s, u, dv[0], v(0.0, 1.0, 0.0)));
                let (n, d2) = jump(&s, u, knot, false);
                normal_jump = normal_jump.max(n);
                second_jump = second_jump.max(d2);
            }
            eprintln!(
                "G2, three nodes, σ = {sigma}: |κ − 1/r| r at most {worst:.1e}; curves off by {:.2e} mm at the samples, {:.2e} mm between; {tangent:.1e}° off the face; across the inner line normals {normal_jump:e}°, S_vv {second_jump:e}",
                off[0], off[1]
            );
            assert!(worst < 1e-6, "σ = {sigma}: {worst:e}");
            assert!(
                off[0] < TOL.fit && off[1] < TOL.fit * 16.0 / 9.0,
                "σ = {sigma}: curves off by {off:?}"
            );
            assert!(tangent < 0.01, "σ = {sigma}: {tangent}°");
            assert!((knot - w6).abs() < 1e-9, "σ = {sigma}: {knot} vs {w6}");
            assert!(
                normal_jump < 1e-9 && second_jump < 1e-9,
                "σ = {sigma}: {normal_jump:e}°, {second_jump:e}"
            );
        }
    }

    /// The trough z = y² / 40 over [0, 10]² (#24168 review): u-curves at y = 0, 5 and 10 (lines
    /// along x), v-curves at x = 0, 5 and 10 (the parabolas `(x, 10 t, 2.5 t²)`). The first
    /// u-curve is G1 against the plane z = 0 (the trough's tangent plane along it, outward +y)
    /// at the strength `su`; with `sv`, the first v-curve is G1 against the trough's tangent
    /// plane along x = 0 (outward +x) at that strength. Each curve crosses three curves, so each
    /// placement that a strength speeds has an inner node.
    fn trough(su: f64, sv: Option<f64>) -> Surface {
        let mut us = vec![strong(
            NetworkCurve {
                curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                condition: Some(Condition::new(
                    Continuity::G1,
                    Box::new(Plane) as Box<dyn CrossFace>,
                )),
            },
            su,
        )];
        for y in [5.0, 10.0] {
            us.push(curve(move |t: f64| v(10.0 * t, y, y * y / 40.0)));
        }
        let side = |x: f64| move |t: f64| v(x, 10.0 * t, 2.5 * t * t);
        let first = match sv {
            Some(sv) => strong(
                NetworkCurve {
                    curve: Box::new(F(side(0.0))),
                    condition: Some(Condition::new(
                        Continuity::G1,
                        Box::new(Given(|at: Vec3| {
                            let norm = (1.0 + det::powi(at.y / 20.0, 2)).sqrt();
                            FaceFrame {
                                normal: v(0.0, -at.y / 20.0, 1.0) / norm,
                                outward: v(1.0, 0.0, 0.0),
                                form: [0.0; 3],
                            }
                        })) as Box<dyn CrossFace>,
                    )),
                },
                sv,
            ),
            None => curve(side(0.0)),
        };
        built(us, vec![first, curve(side(5.0)), curve(side(10.0))])
    }

    /// [`trough`]'s checks: how far its iso-lines are from the six curves (mm, [`iso_off`]);
    /// the largest angle (degrees) between its normal and the plane's along the first u-curve,
    /// and the trough's along the first v-curve; and across the knots at the inner curves
    /// (y = 5 and x = 5) the largest angle between the normals of the pieces that meet there
    /// (degrees) and the largest gap between their second derivatives across (mm per unit²,
    /// [`jump`]); and the surface's spans along u and v.
    fn trough_report(s: &Surface) -> ([f64; 2], [f64; 2], f64, f64, [usize; 2]) {
        let (du, dv) = domain(s);
        let w5 = where_reaches(dv[0], dv[1], 5.0, |w| eval(s, du[0], w).y);
        let u5 = where_reaches(du[0], du[1], 5.0, |u| eval(s, u, dv[0]).x);
        let side = |x: f64| move |t: f64| v(x, 10.0 * t, 2.5 * t * t);
        let row = |y: f64| move |t: f64| v(10.0 * t, y, y * y / 40.0);
        let (ku, kv) = (s.u_knots(), s.v_knots());
        let off = worst_of(&[
            iso_off(kv, |w| eval(s, du[0], w), &side(0.0)),
            iso_off(kv, |w| eval(s, u5, w), &side(5.0)),
            iso_off(kv, |w| eval(s, du[1], w), &side(10.0)),
            iso_off(ku, |u| eval(s, u, dv[0]), &row(0.0)),
            iso_off(ku, |u| eval(s, u, w5), &row(5.0)),
            iso_off(ku, |u| eval(s, u, dv[1]), &row(10.0)),
        ]);
        let (kw, ku) = (knot_near(kv, w5), knot_near(ku, u5));
        assert!(
            (kw - w5).abs() < 1e-9 && (ku - u5).abs() < 1e-9,
            "{kw} {w5} {ku} {u5}"
        );
        let (mut tangent, mut normal_jump, mut second_jump) = ([0.0f64; 2], 0.0f64, 0.0f64);
        for k in 0..=40 {
            let f = f64::from(k) / 40.0;
            let (u, w) = (du[0] + (du[1] - du[0]) * f, dv[0] + (dv[1] - dv[0]) * f);
            let y = eval(s, du[0], w).y;
            tangent = [
                tangent[0].max(normal_off(s, u, dv[0], v(0.0, 0.0, 1.0))),
                tangent[1].max(normal_off(s, du[0], w, v(0.0, -y / 20.0, 1.0))),
            ];
            for (n, d2) in [jump(s, u, kw, false), jump(s, ku, w, true)] {
                normal_jump = normal_jump.max(n);
                second_jump = second_jump.max(d2);
            }
        }
        let count = [spans(s.u_knots()), spans(s.v_knots())];
        (off, tangent, normal_jump, second_jump, count)
    }

    /// G1 with curves inside the network and a strength (#24168 review): [`trough`] with its
    /// first u-curve conditioned at strengths 0.25, 0.5, 2 and 3 (and 1). Each v-curve is placed
    /// through three nodes with its first slope scaled. These built before, but the jump that
    /// scaling the end cubic's slope left at the inner node
    /// ([`g2_with_three_nodes_and_a_strength`]) held the v fit to its finest refinement:
    /// [`MAX_SPANS`] spans at strength 3 against 8 at strength 1 (on the arcs of that test with a
    /// G1 edge: 256 spans at 0.5, [`MAX_SPANS`] at 2 and 3). Now every case builds in fewer than
    /// [`MAX_SPANS`] (24 to 28 at 0.25 to 2, 43 at 3); the curves lie on the surface within the
    /// tolerance at the fit's samples and within `16/9` of it between them ([`iso_off`]); the
    /// surface leaves the plane tangent to it within 0.01°; and across the
    /// inner curves its pieces meet with the same normal and second derivative: it is C2 there.
    #[test]
    fn g1_with_curves_inside_and_a_strength() {
        for sigma in [0.25, 0.5, 1.0, 2.0, 3.0] {
            let s = trough(sigma, None);
            let (off, tangent, normal_jump, second_jump, count) = trough_report(&s);
            eprintln!(
                "trough G1, σ = {sigma}: curves off by {:.2e} mm at the samples, {:.2e} mm between; {:.1e}° off the plane; across the inner curves normals {normal_jump:e}°, second derivatives {second_jump:e}; spans {count:?}",
                off[0], off[1], tangent[0]
            );
            assert!(count[1] < MAX_SPANS, "σ = {sigma}: {count:?} spans");
            assert!(
                off[0] < TOL.fit && off[1] < TOL.fit * 16.0 / 9.0,
                "σ = {sigma}: curves off by {off:?}"
            );
            assert!(tangent[0] < 0.01, "σ = {sigma}: {tangent:?}");
            assert!(
                normal_jump < 1e-9 && second_jump < 1e-9,
                "σ = {sigma}: {normal_jump:e}°, {second_jump:e}"
            );
        }
    }

    /// Conditions on both directions with curves inside the network and strengths (#24168
    /// review): [`trough`] with its first u-curve and its first v-curve conditioned, at
    /// strengths 0.25, 0.5, 2 and 3 on one, on the other and on both, and 0.5 with 2. Every
    /// placement a strength speeds has an inner node. The checks of
    /// [`g1_with_curves_inside_and_a_strength`] hold along both directions, the tangency on
    /// both faces (at most 0.004° off the trough, at 2).
    #[test]
    fn both_ways_with_curves_inside_and_strengths() {
        let mut cases: Vec<[f64; 2]> = vec![[1.0, 1.0]];
        for s in [0.25, 0.5, 2.0, 3.0] {
            cases.extend([[s, 1.0], [1.0, s], [s, s]]);
        }
        cases.extend([[0.5, 2.0], [2.0, 0.5]]);
        for [su, sv] in cases {
            let s = trough(su, Some(sv));
            let (off, tangent, normal_jump, second_jump, count) = trough_report(&s);
            eprintln!(
                "trough both ways, [{su}, {sv}]: curves off by {:.2e} mm at the samples, {:.2e} mm between; {:.1e}° off the plane, {:.1e}° off the trough; across the inner curves normals {normal_jump:e}°, second derivatives {second_jump:e}; spans {count:?}",
                off[0], off[1], tangent[0], tangent[1]
            );
            assert!(
                count[0] < MAX_SPANS && count[1] < MAX_SPANS,
                "[{su}, {sv}]: {count:?} spans"
            );
            assert!(
                off[0] < TOL.fit && off[1] < TOL.fit * 16.0 / 9.0,
                "[{su}, {sv}]: curves off by {off:?}"
            );
            assert!(
                tangent[0] < 0.01 && tangent[1] < 0.01,
                "[{su}, {sv}]: {tangent:?}"
            );
            assert!(
                normal_jump < 1e-9 && second_jump < 1e-9,
                "[{su}, {sv}]: {normal_jump:e}°, {second_jump:e}"
            );
        }
    }

    /// A lean that builds at strength 1 also builds at strengths from 0.1 to 3: the slope error
    /// of the leaning curve's fit is its speed at the crossing times `sin θ`, and the strength
    /// scales that speed. Grading narrows the end span until its error is within tolerance.
    /// G2 at 0.5° and strength 3 needs an end span `2^-14` wide: at `2^-13` only its midpoint
    /// misses (1.02e-5 at the tolerance of 1e-5), below the general floor of a G2 end span
    /// ([`G2_LEAN_FLOOR`]).
    #[test]
    fn a_lean_builds_independently_of_tangent_strength() {
        let net = |sigma: f64, theta: f64, continuity| {
            let rise = 10.0 * det::tan(theta.to_radians());
            let u0 = strong(
                NetworkCurve {
                    curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                    condition: Some(Condition::new(
                        continuity,
                        Box::new(Plane) as Box<dyn CrossFace>,
                    )),
                },
                sigma,
            );
            (
                vec![u0, line(v(0.0, 10.0, rise), v(10.0, 10.0, 0.0))],
                vec![
                    curve(move |t: f64| v(0.0, 10.0 * t, rise * t)),
                    line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0)),
                ],
            )
        };
        for continuity in [Continuity::G1, Continuity::G2] {
            // 0.5° with G2 at high strength also misses in the span beside the end
            // span, by the lean's error carried into it
            for theta in [0.1, 0.15, 0.5] {
                for step in 1..=30 {
                    let sigma = f64::from(step) / 10.0;
                    let (us, vs) = net(sigma, theta, continuity);
                    built(us, vs);
                }
            }
        }
    }

    /// The bow profile of a 10 m hull (#24604): the cubic Bézier with control points
    /// (73.47, 1200), (55.96, −59.92), (49.44, −160), (0, −160) in the plane x = 0 (a sketch on
    /// YZ: its x along world y, its y along world z). It runs about 1260 mm nearly straight and
    /// turns 90° into the keel within its last 100 mm.
    fn bow(t: f64) -> Vec3 {
        let p = [
            (73.47, 1200.0),
            (55.96, -59.92),
            (49.44, -160.0),
            (0.0, -160.0),
        ];
        let s = 1.0 - t;
        let w = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        let (y, z) = p
            .iter()
            .zip(w)
            .fold((0.0, 0.0), |(y, z), (q, w)| (y + q.0 * w, z + q.1 * w));
        v(0.0, y, z)
    }

    /// The distance from `p` to the curve `f` over `[0, 1]`: the nearest of 4000 even samples,
    /// then a golden-section search on the two cells beside it. The search's bracket shrinks to
    /// 1e-12 of the cells, so on a curve of any length here (2 m at most) its error is far below
    /// a fit tolerance (1e-5 mm); a polyline's chord error ([`dist_to`]) is not.
    fn off_curve(p: Vec3, f: &dyn Fn(f64) -> Vec3) -> f64 {
        let n = 4000;
        let d = |t: f64| f(t).distance(p);
        let k = (0..=n)
            .min_by(|a, b| {
                d(f64::from(*a) / f64::from(n)).total_cmp(&d(f64::from(*b) / f64::from(n)))
            })
            .unwrap();
        let (mut lo, mut hi) = (
            (f64::from(k) - 1.0).max(0.0) / f64::from(n),
            (f64::from(k) + 1.0).min(f64::from(n)) / f64::from(n),
        );
        let g = (5.0_f64.sqrt() - 1.0) / 2.0;
        for _ in 0..60 {
            let (a, b) = (hi - g * (hi - lo), lo + g * (hi - lo));
            if d(a) < d(b) {
                hi = b;
            } else {
                lo = a;
            }
        }
        d((lo + hi) / 2.0)
    }

    /// [`iso_off`] with [`off_curve`]: how far the iso-line `at(t)` is from the curve `c`, at the
    /// fit's samples of each span of `knots` ([`SAMPLES`]) and at 400 even steps.
    fn iso_off_exact(knots: &[f64], at: impl Fn(f64) -> Vec3, c: &dyn Fn(f64) -> Vec3) -> [f64; 2] {
        let off = |t: f64| off_curve(at(t), c);
        let samples = knots
            .windows(2)
            .filter(|k| k[1] > k[0])
            .flat_map(|k| SAMPLES.map(|q| k[0] + (k[1] - k[0]) * q))
            .map(off)
            .fold(0.0, f64::max);
        let (lo, hi) = (knots[0], knots[knots.len() - 1]);
        let dense = (0..=400)
            .map(|k| off(lo + (hi - lo) * f64::from(k) / 400.0))
            .fold(0.0, f64::max);
        [samples, dense]
    }

    /// A curve given by a function of its parameter, with joints (pieces that meet tangent).
    struct Jointed<G: FnMut(f64) -> Vec3>(G, Vec<f64>);
    impl<G: FnMut(f64) -> Vec3> NetCurve for Jointed<G> {
        fn point(&mut self, t: f64) -> Option<Vec3> {
            Some((self.0)(t))
        }

        fn joints(&self) -> Vec<f64> {
            self.1.clone()
        }
    }

    /// The hyperbola `y = √((x − x₀)² + ρ²)` in the plane z = `z`, from `x = a` to `x = b`: two
    /// lines at 45° joined by a smooth 90° turn of radius `ρ` at its vertex `x₀`. Run by
    /// `x − x₀ = c sinh u` with `u` even in the parameter, so the samples of the curve's
    /// arc-length table crowd at the turn, `c` setting how much.
    fn hyperbola(
        z: f64,
        [a, b]: [f64; 2],
        x0: f64,
        rho: f64,
        c: f64,
    ) -> impl Fn(f64) -> Vec3 + Clone {
        let (u0, u1) = (det::asinh((a - x0) / c), det::asinh((b - x0) / c));
        move |t: f64| {
            let x = c * det::sinh(u0 + (u1 - u0) * t);
            v(x0 + x, (x * x + rho * rho).sqrt(), z)
        }
    }

    /// The smallest span of a knot vector.
    fn narrowest(knots: &[f64]) -> f64 {
        knots
            .windows(2)
            .map(|k| k[1] - k[0])
            .filter(|w| *w > 0.0)
            .fold(f64::INFINITY, f64::min)
    }

    /// #24604: the bow profile of a 10 m hull ([`bow`]), nearly straight for 1260 mm and then
    /// turning 90° into the keel within 100 mm, lofted to a curve 5 m aft that turns as tightly
    /// at its other end (the bow upside down) and has the joints of the issue's fit point spline
    /// there (at its chord-length fractions, 0.234 and 0.429). The joints give the u-direction
    /// three base intervals, as in the issue, where equal spans doubled until the fit passed
    /// reached 288 spans 1.71e-4 mm off at the fit tolerance of 1e-4 mm, and the next doubling
    /// (576) passed [`MAX_SPANS`]: refused as a curve that turns too sharply. Spans refined only
    /// where the fit misses put short spans at both turns in the one mesh the curves share and
    /// leave the straight parts coarse: the loft builds with fewer than 116 spans, and both
    /// curves lie on the surface within the tolerance at the fit's samples and within `16/9` of
    /// it between them ([`iso_off`]). The bound was 100 while the fit was checked at the quarter
    /// points alone (#24683). For an error of the Hermite remainder's shape the midpoint check
    /// is 16/9 stricter, and with the error falling as `h⁴` that takes up to
    /// `(16/9)^(1/4) = 1.155` times the spans: `100 · 1.155 = 115.5`.
    #[test]
    fn curves_that_turn_tightly_near_their_ends_are_lofted() {
        let (fit, most) = (1e-4, 116);
        let aft = |t: f64| {
            let p = bow(t);
            v(5000.0, p.y, 1040.0 - p.z)
        };
        let chords: [f64; 3] = [
            det::hypot(677.78, 32.06),
            det::hypot(539.35, 169.74),
            det::hypot(432.87, 1596.47),
        ];
        let total: f64 = chords.iter().sum();
        let joints = vec![chords[0] / total, (chords[0] + chords[1]) / total];
        let made = network_surface(
            &Kernel::default(),
            vec![
                curve(bow),
                NetworkCurve {
                    curve: Box::new(Jointed(aft, joints)),
                    condition: None,
                },
            ],
            vec![],
            Tolerances { cross: 1e-3, fit },
        )
        .unwrap();
        let s = match made {
            Ok(s) => s.nurb.as_ref().unwrap().clone(),
            Err(r) => panic!("refused {r:?}"),
        };
        let (_, dv) = domain(&s);
        let ku = s.u_knots();
        let off = worst_of(&[
            iso_off_exact(ku, |u| eval(&s, u, dv[0]), &bow),
            iso_off_exact(ku, |u| eval(&s, u, dv[1]), &aft),
        ]);
        let count = spans(ku);
        eprintln!(
            "#24604 at {fit:e}: {count} spans; curves off by {:.3e} at the samples ({:.2} of the tolerance), {:.3e} between ({:.2})",
            off[0],
            off[0] / fit,
            off[1],
            off[1] / fit
        );
        assert!(count < most, "{fit:e}: {count} spans");
        assert!(
            off[0] <= fit && off[1] <= fit * 16.0 / 9.0,
            "{fit:e}: curves off by {off:?}"
        );
    }

    /// A smooth turn inside one span of the start mesh that needs spans past the last level of
    /// equal spans: the loft of two hyperbolas ([`hyperbola`]) 1414 mm long, their 90° turn of
    /// radius 5 mm at 40 % of their length, inside the start span from 3/8 to 1/2. At the fit
    /// tolerance of 1e-5 mm a cubic spline meets a circle of radius `ρ` with spans of about
    /// `(384/5 tol ρ³)^(1/4)` (the spline's error `5/384 h⁴ |f⁗|`, `|f⁗| = 1/ρ³` by arc
    /// length): 0.56 mm at the turn against 2.8 mm at 1/512. Such spans are far longer than the
    /// length floor ([`fit_direction`], spans of about 746 tol: 0.0075 mm), which stops only
    /// what bends within less (a kink, or a turn of radius below about 0.016 mm here, where
    /// `(384/5 tol ρ³)^(1/4)` reaches that length): the loft builds, with
    /// spans past 1/512, and the curves lie on it within the tolerance at the fit's samples and
    /// within `16/9` of it between them.
    #[test]
    fn a_tight_smooth_turn_is_split_past_the_last_equal_level() {
        let a = hyperbola(0.0, [-400.0, 600.0], 0.0, 5.0, 100.0);
        let b = hyperbola(300.0, [-400.0, 600.0], 0.0, 5.0, 100.0);
        let s = built(vec![curve(a.clone()), curve(b.clone())], vec![]);
        let (_, dv) = domain(&s);
        let ku = s.u_knots();
        let off = worst_of(&[
            iso_off_exact(ku, |u| eval(&s, u, dv[0]), &a),
            iso_off_exact(ku, |u| eval(&s, u, dv[1]), &b),
        ]);
        let narrow = narrowest(ku);
        eprintln!(
            "tight turn: {} spans, the narrowest {narrow:e}; curves off by {:.3e} at the samples, {:.3e} between",
            spans(ku),
            off[0],
            off[1]
        );
        assert!(narrow < 1.0 / 512.0, "{narrow}");
        assert!(
            off[0] <= TOL.fit && off[1] <= TOL.fit * 16.0 / 9.0,
            "curves off by {off:?}"
        );
    }

    /// A line of length `l`, a tangent arc of radius `r` turning left by 90°, and a line of
    /// length `l`, in the plane z = `z`: three pieces run by length, with a joint where each
    /// meets the next (tangent, the curvature jumping there).
    #[derive(Clone, Copy)]
    struct Fillet {
        l: f64,
        r: f64,
        z: f64,
    }

    impl Fillet {
        fn arc(&self) -> f64 {
            self.r * std::f64::consts::FRAC_PI_2
        }

        fn at(&self, t: f64) -> Vec3 {
            let s = t.clamp(0.0, 1.0) * (2.0 * self.l + self.arc());
            if s <= self.l {
                v(s, 0.0, self.z)
            } else if s <= self.l + self.arc() {
                let a = (s - self.l) / self.r;
                v(
                    self.l + self.r * det::sin(a),
                    self.r * (1.0 - det::cos(a)),
                    self.z,
                )
            } else {
                v(self.l + self.r, self.r + s - self.l - self.arc(), self.z)
            }
        }
    }

    impl NetCurve for Fillet {
        fn point(&mut self, t: f64) -> Option<Vec3> {
            Some(self.at(t))
        }

        fn joints(&self) -> Vec<f64> {
            let total = 2.0 * self.l + self.arc();
            vec![self.l / total, (self.l + self.arc()) / total]
        }
    }

    /// Fillets between lines (#24604 review): the loft of a line, a tangent 90° arc and a line
    /// ([`Fillet`]) and its copy 10 mm up, at the fit tolerance of 1e-4 mm. The curvature jumps
    /// at each joint, which a cubic spline with a knot there follows with a misfit falling as
    /// `h²`. Line 17 + R5 + line 17: equal spans built it at 288; a miss judged at the last
    /// level of equal spans beside a coarser span (whose misfit beside the jump is larger than
    /// on equal spans) refused it, 1.33e-4 off. Line 500 + R10 + line 500: equal spans refused
    /// it, and so did a miss beside a joint at the last level, though the joint is tangent and
    /// splitting converges. Both build, the curves on the surface within the tolerance at the
    /// fit's samples and within `16/9` of it between them.
    #[test]
    fn fillets_between_lines_are_lofted() {
        let fit = 1e-4;
        for (l, r) in [(17.0, 5.0), (500.0, 10.0)] {
            let (a, b) = (Fillet { l, r, z: 0.0 }, Fillet { l, r, z: 10.0 });
            let made = network_surface(
                &Kernel::default(),
                vec![
                    NetworkCurve {
                        curve: Box::new(a),
                        condition: None,
                    },
                    NetworkCurve {
                        curve: Box::new(b),
                        condition: None,
                    },
                ],
                vec![],
                Tolerances { cross: 1e-3, fit },
            )
            .unwrap();
            let s = match made {
                Ok(s) => s.nurb.as_ref().unwrap().clone(),
                Err(e) => panic!("line {l} + R{r}: refused {e:?}"),
            };
            let (_, dv) = domain(&s);
            let ku = s.u_knots();
            let off = worst_of(&[
                iso_off_exact(ku, |u| eval(&s, u, dv[0]), &|t| a.at(t)),
                iso_off_exact(ku, |u| eval(&s, u, dv[1]), &|t| b.at(t)),
            ]);
            eprintln!(
                "line {l} + R{r} + line {l}: {} spans; curves off by {:.3e} at the samples, {:.3e} between",
                spans(ku),
                off[0],
                off[1]
            );
            assert!(
                off[0] <= fit && off[1] <= fit * 16.0 / 9.0,
                "line {l} + R{r}: curves off by {off:?}"
            );
        }
    }

    /// A fillet ([`Fillet`], R5) whose first joint falls 2e-9 or 2e-8 of the parameter past
    /// even sample 104 of the arc-length table (lines of `l = (π r / 2) x / (1 − 2x)` put the
    /// joint at `x`, about 17 mm). Kept beside the joint, that sample left a table cell about
    /// 1e-6 of its neighbour: the piece's spline through it was singular at 2e-9 (the curve
    /// failed to measure), and at 2e-8 it amplified the rounding in that cell's chord and end
    /// slope (the placed curve's speed 1 % off beside the joint). An inner sample within half a
    /// cell of a joint is left out, so each cell here is 0.5 to 1.5 even cells. The placed curve
    /// then runs at steady speed: `|P(s + η) − P(s − η)| / (2η · length)` is within 1e-3 of 1 for
    /// two cells each side of the joint. On the lines a chord is the arc, the map from length to
    /// parameter is linear and the cubic reproduces it: 1 to rounding. On the arc a chord of a
    /// cell turning θ is short by θ²/24 relative, with θ ≤ 1.5 L / (256 r) = 0.049 rad for the
    /// length L = 41.9 mm: at most 1.0e-4. The bound leaves ten times that for the spline's swing
    /// between its end slopes (the curve's own speed) and the chords. The fillet then lofts as
    /// the 17 + R5 + 17 fillet does ([`fillets_between_lines_are_lofted`]).
    #[test]
    fn a_joint_just_past_a_table_sample_is_placed_at_steady_speed() {
        let (r, fit) = (5.0, 1e-4);
        let cell = 1.0 / TABLE as f64;
        for past in [2e-9, 2e-8] {
            let x = 104.0 * cell + past;
            let l = r * std::f64::consts::FRAC_PI_2 * x / (1.0 - 2.0 * x);
            let (a, b) = (Fillet { l, r, z: 0.0 }, Fillet { l, r, z: 10.0 });
            let mut t = match Track::new(
                v_id(0),
                NetworkCurve {
                    curve: Box::new(a),
                    condition: None,
                },
            ) {
                Ok(t) => t,
                Err(e) => panic!("{past:e} past: not measured, {e:?}"),
            };
            let joint = t.joints[0];
            let eta = 1e-7;
            let mut worst = 0.0f64;
            for i in -200..=200 {
                let s = joint + cell * f64::from(i) / 100.0;
                let speed = t
                    .point(s + eta)
                    .unwrap()
                    .distance(t.point(s - eta).unwrap())
                    / (2.0 * eta * t.length);
                worst = worst.max((speed - 1.0).abs());
            }
            let made = network_surface(
                &Kernel::default(),
                vec![
                    NetworkCurve {
                        curve: Box::new(a),
                        condition: None,
                    },
                    NetworkCurve {
                        curve: Box::new(b),
                        condition: None,
                    },
                ],
                vec![],
                Tolerances { cross: 1e-3, fit },
            )
            .unwrap();
            let s = match made {
                Ok(s) => s.nurb.as_ref().unwrap().clone(),
                Err(e) => panic!("{past:e} past: refused {e:?}"),
            };
            let (_, dv) = domain(&s);
            let ku = s.u_knots();
            let off = worst_of(&[
                iso_off_exact(ku, |u| eval(&s, u, dv[0]), &|t| a.at(t)),
                iso_off_exact(ku, |u| eval(&s, u, dv[1]), &|t| b.at(t)),
            ]);
            eprintln!(
                "joint {past:e} past a sample: speed off by {worst:.3e} beside it; {} spans, curves off by {:.3e} at the samples, {:.3e} between",
                spans(ku),
                off[0],
                off[1]
            );
            assert!(worst < 1e-3, "{past:e} past: speed off by {worst:e}");
            assert!(
                off[0] <= fit && off[1] <= fit * 16.0 / 9.0,
                "{past:e} past: curves off by {off:?}"
            );
        }
    }

    /// A declared corner beside a short piece (#24604 review): a line 100 mm long, a joint where
    /// it turns by 2°, and a line 0.2 mm long, lofted with its copy 10 mm up at the fit
    /// tolerance of 1e-4 mm. Equal spans refused it, 2.08e-3 off at their last level. The short
    /// piece is one base interval, its spans much narrower than the long side's at the same
    /// level: a rule that took it for the coarser side postponed the miss beside the joint, and
    /// grading then split the long side past the last level, where it was fitted. A miss beside
    /// a joint where the curve turns is refused at once, naming the joint.
    #[test]
    fn a_corner_beside_a_short_piece_is_refused() {
        struct Bent(f64);
        impl NetCurve for Bent {
            fn point(&mut self, t: f64) -> Option<Vec3> {
                let s = t.clamp(0.0, 1.0) * 100.2;
                let (sn, cs) = det::sin_cos(2.0_f64.to_radians());
                Some(if s <= 100.0 {
                    v(s, 0.0, self.0)
                } else {
                    v(100.0 + (s - 100.0) * cs, (s - 100.0) * sn, self.0)
                })
            }

            fn joints(&self) -> Vec<f64> {
                vec![100.0 / 100.2]
            }

            fn sharpest_joint(&self) -> Option<(Vec3, f64)> {
                Some((v(100.0, 0.0, self.0), 2.0_f64.to_radians()))
            }
        }
        let r = network_surface(
            &Kernel::default(),
            vec![
                NetworkCurve {
                    curve: Box::new(Bent(0.0)),
                    condition: None,
                },
                NetworkCurve {
                    curve: Box::new(Bent(10.0)),
                    condition: None,
                },
            ],
            vec![],
            Tolerances {
                cross: 1e-3,
                fit: 1e-4,
            },
        )
        .unwrap();
        assert!(
            matches!(
                r,
                Err(NetworkSurfaceRefusal::NotFitted {
                    what: Fitted::Curve(_),
                    joint: Some(([x, ..], angle)),
                    ..
                }) if (x - 100.0).abs() < 1e-9 && (angle - 2.0_f64.to_radians()).abs() < 1e-12
            ),
            "{:?}",
            r.map(|_| "built")
        );
    }

    /// A declared corner that misses only at a midpoint is split (#24683): two lines of 18.6 mm
    /// that meet at a joint where the curve turns by 1.01°, just past [`TANGENT_TOL`], lofted
    /// with its copy 10 mm up at the fit tolerance of 1e-4 mm. Checked at the quarter points it
    /// built with 36 spans. The midpoint check finds a miss beside the joint at the last level of
    /// equal spans and splits it: 38 spans. Judged by the late-miss rules, that midpoint miss
    /// would refuse the network as a corner, 1.02e-4 off: those rules take quarter-point values
    /// ([`KINK_QUARTER`]), and the same kink reads 1.035 times as much at the midpoint.
    #[test]
    fn a_corner_that_misses_only_at_a_midpoint_is_split() {
        #[derive(Clone, Copy)]
        struct Bent(f64);
        impl Bent {
            fn at(self, t: f64) -> Vec3 {
                let s = t.clamp(0.0, 1.0) * 37.2;
                let (sn, cs) = det::sin_cos(1.01_f64.to_radians());
                if s <= 18.6 {
                    v(s, 0.0, self.0)
                } else {
                    v(18.6 + (s - 18.6) * cs, (s - 18.6) * sn, self.0)
                }
            }
        }
        impl NetCurve for Bent {
            fn point(&mut self, t: f64) -> Option<Vec3> {
                Some(self.at(t))
            }

            fn joints(&self) -> Vec<f64> {
                vec![0.5]
            }

            fn sharpest_joint(&self) -> Option<(Vec3, f64)> {
                Some((v(18.6, 0.0, self.0), 1.01_f64.to_radians()))
            }
        }
        let (a, b) = (Bent(0.0), Bent(10.0));
        let fit = 1e-4;
        let made = network_surface(
            &Kernel::default(),
            vec![
                NetworkCurve {
                    curve: Box::new(a),
                    condition: None,
                },
                NetworkCurve {
                    curve: Box::new(b),
                    condition: None,
                },
            ],
            vec![],
            Tolerances { cross: 1e-3, fit },
        )
        .unwrap();
        let s = match made {
            Ok(s) => s.nurb.as_ref().unwrap().clone(),
            Err(r) => panic!("refused {r:?}"),
        };
        let (_, dv) = domain(&s);
        let ku = s.u_knots();
        let off = worst_of(&[
            iso_off_exact(ku, |u| eval(&s, u, dv[0]), &|t| a.at(t)),
            iso_off_exact(ku, |u| eval(&s, u, dv[1]), &|t| b.at(t)),
        ]);
        eprintln!(
            "corner of 1.01° between lines of 18.6 mm: {} spans; curves off by {:.3e} at the samples, {:.3e} between",
            spans(ku),
            off[0],
            off[1]
        );
        assert!(off[0] <= fit, "curves off by {off:?}");
    }

    /// The start mesh is not graded for neighbouring base intervals of very different width:
    /// curves crossed at 0, 1 and 10 mm along x, so the two base intervals are about 1:9 and the
    /// start mesh cuts each into 4 spans, nine times as wide in the second. Straight lines fit
    /// there: the surface has those 8 spans, as with equal spans. With a turn near the far end
    /// (a hyperbola, radius 2 mm, at 9.5 mm along) the fit refines and grades the far spans;
    /// the narrow interval keeps the start mesh's breaks bit for bit (`a + (b − a) k / 4`), and
    /// the wide interval's first span stays more than twice as wide as them: grading splits a
    /// span only beside a refined one, never for a span of the start mesh.
    #[test]
    fn the_start_mesh_is_not_graded_between_its_intervals() {
        let start = |ku: &[f64]| {
            let b = knot_near(ku, 0.1);
            let want: Vec<f64> = (0..=4)
                .map(|k| match k {
                    0 => 0.0,
                    4 => b,
                    _ => b * f64::from(k) / 4.0,
                })
                .collect();
            (b, want)
        };
        let lines = |z: f64| line(v(0.0, 0.0, z), v(10.0, 0.0, z));
        let side = |p: Vec3| line(p, p + v(0.0, 0.0, 5.0));
        let s = built(
            vec![lines(0.0), lines(5.0)],
            [0.0, 1.0, 10.0]
                .iter()
                .map(|&x| side(v(x, 0.0, 0.0)))
                .collect(),
        );
        let mut ku = s.u_knots().to_vec();
        ku.dedup();
        let (b, want) = start(&ku);
        assert_eq!(spans(&ku), 8, "{ku:?}");
        assert_eq!(&ku[..5], want.as_slice());
        assert!((b - 0.1).abs() < 1e-9, "{b}");
        let rho = 2.0;
        let along = |z: f64| hyperbola(z, [0.0, 10.0], 9.5, rho, rho);
        let at = |x: f64| v(x, ((x - 9.5) * (x - 9.5) + rho * rho).sqrt(), 0.0);
        let s = built(
            vec![curve(along(0.0)), curve(along(5.0))],
            [0.0, 1.0, 10.0].iter().map(|&x| side(at(x))).collect(),
        );
        let mut ku = s.u_knots().to_vec();
        ku.dedup();
        let (b, want) = start(&ku);
        eprintln!(
            "1:9 intervals and a turn: crossing at {b}, {} spans, breaks {ku:?}",
            spans(&ku)
        );
        assert!((b - 0.1).abs() < 0.03, "{b}");
        assert!(spans(&ku) > 8, "the turn is refined: {ku:?}");
        assert_eq!(&ku[..5], want.as_slice());
        // the wide interval's first span stays more than twice as wide as the narrow spans
        // beside it: grading splits a span beside a refined one only
        assert!(ku[5] - b > 2.0 * (b / 4.0), "{ku:?}");
    }

    /// The floor of an end span where two derivatives are given ([`G2_END_FLOOR`]) holds for
    /// every target of the direction (#24604 review). The targets share the mesh: a line that
    /// gives two derivatives at the start, and a field that gives none there, running at 1e5
    /// per unit (so half the polyline of a span 2e-7 wide is past the length floor, 746 tol at
    /// 1e-5) with a smooth step of 10 within the first 2e-5. A cubic spline meets the step only
    /// with spans of about `(384/5 tol / |f⁗|)^(1/4)`, `|f⁗| ≈ 10 / (2e-5)⁴`: 1.9e-6, narrower
    /// than the 2.7e-6 at which the line's interpolation system with two end derivatives is
    /// singular to the LU's pivot floor. The field's misses split the end span until it is at
    /// the floor, and then refuse as not fitted, never failed.
    ///
    /// Grading keeps that floor too. Base breaks at 0, 3e-4, 3.5e-4, 0.2, … give a start mesh
    /// of one span per interval: an end span 3e-4 wide beside one 5e-5 wide. The field has a
    /// bump of 2e-5 (width 8e-6) at 3.375e-4, in the narrow span: that span is split, the end
    /// span never misses, and grading would halve it (3e-4 against twice 2.5e-5) to a half
    /// width of 7.5e-5. It is left 3e-4 wide: the space's first knot, the G2 end's extra knot
    /// at the end span's middle, is at least the floor.
    #[test]
    fn a_g2_end_span_keeps_its_floor_for_every_target() {
        let tol = 1e-5;
        let ramp = |x: f64| {
            let e = |y: f64| if y > 0.0 { det::exp(-1.0 / y) } else { 0.0 };
            e(x) / (e(x) + e(1.0 - x))
        };
        let target = |what: Fitted, value: Box<dyn FnMut(f64) -> Step<Vec3>>, ders| Target {
            what,
            value,
            ders,
            tol,
            joint: None,
            joints: Vec::new(),
            lean: [None, None],
        };
        let mut targets = [
            target(
                Fitted::Curve(u_id(0)),
                Box::new(|x: f64| Ok(v(1000.0 * x, 0.0, 0.0))),
                [vec![v(1000.0, 0.0, 0.0), Vec3::ZERO], Vec::new()],
            ),
            target(
                Fitted::CrossTangent(u_id(0)),
                Box::new(move |x: f64| Ok(v(1e5 * x, 10.0 * ramp(x / 2e-5), 0.0))),
                [Vec::new(), Vec::new()],
            ),
        ];
        let r = fit_direction(&Kernel::default(), &[0.0, 1.0], [2, 0], &mut targets, false);
        assert!(
            matches!(
                r,
                Err(Stop::Refused(NetworkSurfaceRefusal::NotFitted {
                    what: Fitted::CrossTangent(_),
                    ..
                }))
            ),
            "{:?}",
            r.map(|_| "fitted")
        );
        let mut targets = [
            target(
                Fitted::Curve(u_id(0)),
                Box::new(|x: f64| Ok(v(1000.0 * x, 0.0, 0.0))),
                [vec![v(1000.0, 0.0, 0.0), Vec3::ZERO], Vec::new()],
            ),
            target(
                Fitted::CrossTangent(u_id(0)),
                Box::new(move |x: f64| {
                    let y = (x - 3.375e-4) / 8e-6;
                    Ok(v(1e5 * x, 2e-5 * det::exp(-y * y), 0.0))
                }),
                [Vec::new(), Vec::new()],
            ),
        ];
        let base = [0.0, 3e-4, 3.5e-4, 0.2, 0.4, 0.6, 0.8, 0.9, 1.0];
        let r = fit_direction(&Kernel::default(), &base, [2, 0], &mut targets, false);
        let first = r.as_ref().map(|(space, _)| {
            let mut k = space.knots().to_vec();
            k.dedup();
            k.get(1).copied().unwrap_or(0.0)
        });
        assert!(
            first.as_ref().is_ok_and(|k| *k >= G2_END_FLOOR),
            "{first:?}"
        );
    }

    /// A cross-boundary field with a kink, as the face's second derivatives have where the edge
    /// crosses a knot line of the face (#37172): `f(x) = (0, max(0, x − 1/3), 0)` on one base
    /// interval, at a tolerance of 6e-5. A cubic spline is off a kink whose slope jumps by `J`
    /// by about `0.0766 J h` in spans `h` wide ([`KINK_QUARTER`]): 1.5e-4 on the last equal
    /// level (`h` = 1/512), so it is split past that level, to widths near 1/2048. Half the
    /// field's change over such a span, `h / 2`, times `2 × 0.0766 sin(TANGENT_TOL / 2)` is
    /// 1.3e-6, far below the tolerance: a curve's length rule would refuse it there. A field
    /// that jumps by 0.01 at the same place is off by a share of the jump in every width, far
    /// past the tolerance, and is refused.
    #[test]
    fn a_field_with_a_kink_is_split_past_the_last_equal_level() {
        let tol = 6e-5;
        let at = 1.0 / 3.0;
        let target = |value: Box<dyn FnMut(f64) -> Step<Vec3>>| Target {
            what: Fitted::CrossTangent(u_id(0)),
            value,
            ders: [Vec::new(), Vec::new()],
            tol,
            joint: None,
            joints: Vec::new(),
            lean: [None, None],
        };
        let fit =
            |t: Target| fit_direction(&Kernel::default(), &[0.0, 1.0], [0, 0], &mut [t], false);
        let kink = move |x: f64| v(0.0, (x - at).max(0.0), 0.0);
        let (space, ctrls) = match fit(target(Box::new(move |x| Ok(kink(x))))) {
            Ok(fitted) => fitted,
            Err(e) => panic!("refused: {e:?}"),
        };
        let off = space.eval(&ctrls[0], at, 0).unwrap().distance(kink(at));
        assert!(off <= 2.0 * tol, "off by {off:e} at the kink");
        let mut knots = space.knots().to_vec();
        knots.dedup();
        let narrowest = knots.windows(2).map(|w| w[1] - w[0]).fold(1.0, f64::min);
        assert!(narrowest < 1.0 / 512.0, "narrowest span {narrowest:e}");
        let jump = move |x: f64| v(0.0, if x < at { 0.0 } else { 0.01 }, 0.0);
        let r = fit(target(Box::new(move |x| Ok(jump(x)))));
        assert!(
            matches!(
                r,
                Err(Stop::Refused(NetworkSurfaceRefusal::NotFitted {
                    what: Fitted::CrossTangent(_),
                    ..
                }))
            ),
            "{:?}",
            r.map(|_| "fitted")
        );
    }

    /// A lean is named as the cause of a late miss only where it accounts for it (#24605
    /// review). A line rising at 0.5° from a G1 face, fitted with the face's tangent as its
    /// end derivative: grading fits the slope mismatch within tolerance. The same line
    /// with an undeclared 5° kink 0.01 or 0.015 mm from the face, in the span beside the
    /// final end span or the one that holds the same point on coarser meshes, still
    /// refuses: the kink's error exceeds what the lean carries there, so it is subject to
    /// the interior length floor.
    #[test]
    fn a_lean_is_named_only_where_it_accounts_for_the_misfit() {
        let lean = Lean {
            boundary: u_id(0),
            slope: 10.0 * det::sin(0.5_f64.to_radians()),
            degrees: 0.5,
            strength: 1.0,
        };
        let rise = det::tan(0.5_f64.to_radians());
        let kink = det::tan(5.0_f64.to_radians());
        let fitted = |bend: f64, at: f64| {
            let mut targets = [Target {
                what: Fitted::Curve(v_id(0)),
                value: Box::new(move |x: f64| {
                    Ok(v(
                        0.0,
                        10.0 * x,
                        10.0 * (rise * x + bend * (x - at).max(0.0)),
                    ))
                }),
                ders: [vec![v(0.0, 10.0, 0.0)], Vec::new()],
                tol: TOL.fit,
                joint: None,
                joints: Vec::new(),
                lean: [Some(lean), None],
            }];
            fit_direction(&Kernel::default(), &[0.0, 1.0], [1, 0], &mut targets, false)
                .map(|_| "fitted")
        };
        let r = fitted(0.0, 1e-3);
        assert!(r.is_ok(), "{r:?}");
        for at in [1e-3, 1.5e-3] {
            let r = fitted(kink, at);
            assert!(
                matches!(
                    r,
                    Err(Stop::Refused(NetworkSurfaceRefusal::NotFitted {
                        what: Fitted::Curve(id),
                        joint: None,
                        ..
                    })) if id == v_id(0)
                ),
                "{at}: {r:?}"
            );
        }
    }

    /// A failure of the spline space keeps its reason and the fit it was making (#34253): it
    /// was passed on as the bare status 1001. Any other failure is passed on as it was.
    #[test]
    fn a_failed_spline_space_fit_is_refused_with_its_reason() {
        use crate::geom::spline_space::{error, Refusal};
        let what = Some(Fitted::Curve(v_id(1)));
        let r = fit_failed(Stop::Failed(error(Refusal::Singular)), what);
        assert!(
            matches!(
                r,
                Stop::Refused(NetworkSurfaceRefusal::FitFailed {
                    what: Some(Fitted::Curve(id)),
                    failure: NurbsFailure::Singular,
                }) if id == v_id(1)
            ),
            "{r:?}"
        );
        let r = fit_failed(Stop::Failed(error(Refusal::Knots)), None);
        assert!(
            matches!(
                r,
                Stop::Refused(NetworkSurfaceRefusal::FitFailed {
                    what: None,
                    failure: NurbsFailure::Knots,
                })
            ),
            "{r:?}"
        );
        let r = fit_failed(Stop::Failed(bad("not the spline space")), what);
        assert!(matches!(r, Stop::Failed(_)), "{r:?}");
    }

    /// A periodic fit (a tube's, round its rings) fails as the spline space's own fits do, so it
    /// is refused with its reason the same way: a cubic on one span has four unknowns, and two
    /// nodes and three seam rows are five conditions, which the space refuses.
    #[test]
    fn a_failed_periodic_fit_is_refused_with_its_reason() {
        use crate::geom::spline_space::{Interpolant, Space};
        let space = Space::polynomial(3, 0.0, 1.0).unwrap();
        let Err(e) = Interpolant::periodic(space, vec![0.0, 0.5]) else {
            panic!("five conditions on four unknowns were solved");
        };
        let want = *e.nurbs_failure().unwrap();
        let r = fit_failed(Stop::Failed(e), Some(Fitted::Curve(u_id(0))));
        assert!(
            matches!(
                r,
                Stop::Refused(NetworkSurfaceRefusal::FitFailed {
                    what: Some(Fitted::Curve(id)),
                    failure,
                }) if id == u_id(0) && failure == want
            ),
            "{r:?}"
        );
    }

    /// A failed fit of strength 1's surface, which the fold check compares with, is refused
    /// with its reason (#34253 review): it was taken for a strength not proved, whose advice is
    /// a lower strength. A refusal of strength 1's geometry still leaves the strength not
    /// proved, and a failure of the kernel passes on.
    #[test]
    fn a_failed_fit_at_strength_one_passes_through_the_fold_check() {
        let first = FoldCheck {
            curve: u_id(0),
            strength: 2.5,
            along_u: true,
            end: 0,
            tol: 1e-6,
        };
        let failed = NetworkSurfaceRefusal::FitFailed {
            what: None,
            failure: NurbsFailure::Singular,
        };
        let r = compared_with(Err(Stop::Refused(failed)), &first).err();
        assert!(
            matches!(
                r,
                Some(Stop::Refused(NetworkSurfaceRefusal::FitFailed {
                    what: None,
                    failure: NurbsFailure::Singular,
                }))
            ),
            "{r:?}"
        );
        let turns = NetworkSurfaceRefusal::TangentTurnsBack { curve: v_id(1) };
        let r = compared_with(Err(Stop::Refused(turns)), &first).err();
        assert!(
            matches!(
                r,
                Some(Stop::Refused(NetworkSurfaceRefusal::StrengthNotProved {
                    curve,
                    strength,
                    largest,
                })) if curve == u_id(0) && strength == 2.5 && largest == 1.0
            ),
            "{r:?}"
        );
        let r = compared_with(Err(Stop::Failed(bad("not the spline space"))), &first).err();
        assert!(matches!(r, Some(Stop::Failed(_))), "{r:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
