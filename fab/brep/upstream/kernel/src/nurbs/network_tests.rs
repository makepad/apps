
    use super::*;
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
        let s = network_surface(u, vs, TOL).unwrap().unwrap();
        s.nurb.as_ref().unwrap().clone()
    }

    fn refused(u: Vec<NetworkCurve>, vs: Vec<NetworkCurve>) -> NetworkSurfaceRefusal {
        network_surface(u, vs, TOL).unwrap().unwrap_err()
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
            network_surface(vec![apex(c)], vec![line(a, c), line(c, b)], TOL),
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
            condition: Some((Continuity::G1, Box::new(Plane))),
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
            condition: Some((Continuity::G1, Box::new(Faint) as Box<dyn CrossFace>)),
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
            condition: Some((g, c)),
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
                condition: Some((g, Box::new(Cylinder(r)) as Box<dyn CrossFace>)),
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
            condition: Some((Continuity::G1, Box::new(Plane) as Box<dyn CrossFace>)),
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
        let u0 = NetworkCurve {
            curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
            condition: Some((Continuity::G1, Box::new(plane) as Box<dyn CrossFace>)),
        };
        let v0 = NetworkCurve {
            curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
            condition: Some((Continuity::G1, Box::new(saddle) as Box<dyn CrossFace>)),
        };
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
            condition: Some((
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
                condition: Some((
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
            condition: Some((
                Continuity::G1,
                Box::new(plane(v(0.0, 1.0, 0.0))) as Box<dyn CrossFace>,
            )),
        };
        let v0 = NetworkCurve {
            curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
            condition: Some((Continuity::G1, Box::new(bump) as Box<dyn CrossFace>)),
        };
        let edge = |a: Vec3, b: Vec3, outward: Option<Vec3>| NetworkCurve {
            curve: Box::new(F(move |t: f64| lerp(a, b, t))),
            condition: outward.map(|o| (Continuity::G1, Box::new(plane(o)) as Box<dyn CrossFace>)),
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
    /// `SHARP_TOL_DER` at the quarter points of each span, so within 16/9 of it at the midpoint
    /// (the Hermite remainder `t²(1 − t)²`, [`SAMPLES`]). `β` is at most 1/4 (`u (1 − u)`; with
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
    #[test]
    fn a_face_bending_sharply_at_a_corner_is_local() {
        for c in [0.3, 1.0, 3.0, 10.0] {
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
        // c = 30: the bending face's own field (up to 64 per unit, with its slope 3000 at the
        // corner) is not fitted within 512 spans of the v-direction, before any weighting.
        //
        // No test reaches CornerNotFitted, and none can cheaply: the corner's cell needs
        // `tol_der / (CORNER_PEAK s)` for a residual slope `s` at the corner, and goes below the
        // break floor (4e-12) only for `s` near 1e9 times the fields' tolerance, while a field
        // whose slope at the corner is 3000 times its size already fails its own fit, as here.
        // Away from the corner the terms are the fields' splines times a weight that is smooth
        // at the scale of the distance to the corner, which the graded mesh resolves.
        for r in [0.5, 1.0, 2.0] {
            let (us, vs) = sharp_curves(30.0, r, [false, false]);
            let got = network_surface(us, vs, TOL).unwrap();
            assert!(
                matches!(
                    got,
                    Err(NetworkSurfaceRefusal::NotFitted {
                        what: Fitted::CrossTangent(id),
                        joint: None,
                        ..
                    }) if id == v_id(0)
                ),
                "c = 30, r = {r}: {:?}",
                got.map(|_| "built")
            );
        }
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
        let cond = |side: usize| g1[side].then(|| (Continuity::G1, known_face(kn, side)));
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
                condition: Some((Continuity::G1, Box::new(plane) as Box<dyn CrossFace>)),
            };
            let v0 = NetworkCurve {
                curve: Box::new(F(|t: f64| v(0.0, 10.0 * t, 0.0))),
                condition: Some((Continuity::G1, Box::new(tilted) as Box<dyn CrossFace>)),
            };
            (
                vec![u0, line(v(0.0, 10.0, 0.0), v(10.0, 10.0, 0.0))],
                vec![v0, line(v(10.0, 0.0, 0.0), v(10.0, 10.0, 0.0))],
                (s, c),
            )
        };
        // 0.05°: builds. 0.5°: each curve is fitted with the crossing face's field as its end
        // derivative, so its own tangent, 0.5° out of the other face, is a misfit at its end
        // that no number of spans takes (as on main for a crossing curve that leans out of its
        // face within the 1°): refused as leaning, naming the first u-curve and the first
        // v-curve's face. Taking the curve's lean into the field is a follow-up.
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
        let (us, vs, _) = net(0.5);
        let r = refused(us, vs);
        assert!(
            matches!(r, NetworkSurfaceRefusal::LeansOffFace { curve, boundary, degrees }
                if curve == u_id(0) && boundary == v_id(0) && (degrees - 0.5).abs() < 1e-6),
            "{r:?}"
        );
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
    /// `0.17 h · 10 sin θ` in the end span of width `h` (at least 1/512): within the 1e-5 mm
    /// fit tolerance for 0.05° (1.4e-6 at 1/128 already), not for 0.5° (2.9e-5 at 1/512). So
    /// 0.05° builds and 0.5° is refused as leaning, naming both curves and the angle. A curve
    /// with a kink that meets the face tangent to it is still not fitted.
    #[test]
    fn a_curve_leaning_out_of_a_face_is_refused_as_leaning() {
        let net = |theta: f64, kink: f64| {
            let rise = 10.0 * det::tan(theta.to_radians());
            let u0 = NetworkCurve {
                curve: Box::new(F(|t: f64| v(10.0 * t, 0.0, 0.0))),
                condition: Some((Continuity::G1, Box::new(Plane) as Box<dyn CrossFace>)),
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
        let (us, vs) = net(0.5, 0.0);
        let r = refused(us, vs);
        assert!(
            matches!(r, NetworkSurfaceRefusal::LeansOffFace { curve, boundary, degrees }
                if curve == v_id(0) && boundary == u_id(0) && (degrees - 0.5).abs() < 1e-3),
            "{r:?}"
        );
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
            network_surface(vec![l([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])], vec![], TOL),
            Ok(Ok(_))
        ));
        assert!(!matches!(network_surface(vec![], vec![], TOL), Ok(Ok(_))));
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
            NetworkSurfaceRefusal::Closed { curve: u_id(0) }
        );
        assert_eq!(
            refused(
                vec![l([0.0; 3], [0.0; 3]), l([0.0, 0.0, 1.0], [1.0, 0.0, 1.0])],
                vec![]
            ),
            NetworkSurfaceRefusal::NoLength { curve: u_id(0) }
        );
        let nan = network_surface(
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
                condition: Some((Continuity::G2, Box::new(Plane) as Box<dyn CrossFace>)),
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
