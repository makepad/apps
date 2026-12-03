
    use super::*;
    use crate::math::det;

    /// A homogeneous Bezier curve at `t` (de Casteljau), as a Euclidean point.
    fn at(h: &[[f64; 4]], t: f64) -> Point3 {
        let mut c = h.to_vec();
        for r in 1..c.len() {
            for i in 0..c.len() - r {
                let next = c[i + 1];
                for (a, b) in c[i].iter_mut().zip(next) {
                    *a = (1.0 - t) * *a + t * b;
                }
            }
        }
        Vec3::new(c[0][0] / c[0][3], c[0][1] / c[0][3], c[0][2] / c[0][3])
    }

    fn euclid_of(h: &[f64; 4]) -> Point3 {
        Vec3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3])
    }

    /// The spring curve from `p` (leaving along `tp`) to `q` (arriving along `tq`) on `face`
    /// lies on it to 1e-12 of `size` (33 stations a half), starts at P and Q, leaves them
    /// along their tangents, and its halves meet. The tangents to 1e-10 rad: each passes
    /// through the face's parameter-plane map and back (tan of half the angle about the
    /// axis), which leaves a rounding of order 1e-11 at these sizes.
    fn on_face(face: &Face, p: Point3, tp: Vec3, q: Point3, tq: Vec3, size: f64) {
        let sc = spring_curve(face, p, tp, q, tq).unwrap();
        for half in [&sc.from_p, &sc.from_q] {
            for i in 0..=32 {
                let x = at(&half.curve, f64::from(i) / 32.0);
                let d = face.distance(x).0.abs();
                assert!(d <= 1e-12 * size, "{:?}: {d} off at {i}", face.kind);
            }
        }
        let (fp, fq) = (&sc.from_p.curve, &sc.from_q.curve);
        assert!(euclid_of(&fp[0]).distance(p) <= 1e-12 * size);
        assert!(euclid_of(&fq[0]).distance(q) <= 1e-12 * size);
        let (ep, eq) = (euclid_of(fp.last().unwrap()), euclid_of(fq.last().unwrap()));
        assert!(
            ep.distance(eq) <= 1e-12 * size,
            "halves apart by {}",
            ep.distance(eq)
        );
        let angle = |a: Vec3, b: Vec3| det::atan2(a.cross(b).length(), a.dot(b));
        let leave_p = euclid_of(&fp[1]) - euclid_of(&fp[0]);
        let leave_q = euclid_of(&fq[1]) - euclid_of(&fq[0]);
        assert!(angle(leave_p, tp) <= 1e-10, "{}", angle(leave_p, tp));
        assert!(angle(leave_q, -tq) <= 1e-10, "{}", angle(leave_q, -tq));
    }

    /// A point and the unit tangent of the curve `(theta, h)(s)` on a surface of revolution
    /// about z of radius `rho(h)`, at s (central differences of the closed form, 1e-6).
    fn on_revolution(
        rho: impl Fn(f64) -> f64,
        theta: impl Fn(f64) -> f64,
        h: impl Fn(f64) -> f64,
        s: f64,
    ) -> (Point3, Vec3) {
        let x = |s: f64| {
            let (t, z) = (theta(s), h(s));
            Vec3::new(rho(z) * det::cos(t), rho(z) * det::sin(t), z)
        };
        let d = 1e-6;
        (x(s), (x(s + d) - x(s - d)).unitize().unwrap())
    }

    #[test]
    fn spring_curves_lie_on_a_cylinder_a_cone_and_a_sphere() {
        let cylinder = Face {
            point: Vec3::new(0.0, 0.0, 0.0),
            kind: FaceKind::Cylinder,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 10.0,
            ..Face::default()
        };
        let theta = |s: f64| 0.3 + 0.6 * s;
        let h = |s: f64| 2.0 + s + 0.5 * s * (1.0 - s);
        let (p, tp) = on_revolution(|_| 10.0, theta, h, 0.0);
        let (q, tq) = on_revolution(|_| 10.0, theta, h, 1.0);
        on_face(&cylinder, p, tp, q, tq, 10.0);

        // a cone of apex the origin, radius h / 2 at h along z
        let cone = Face {
            point: Vec3::new(0.0, 0.0, 0.0),
            kind: FaceKind::Cone,
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 0.0,
            slope: 0.5,
            ..Face::default()
        };
        let h = |s: f64| 6.0 + 2.0 * s + 0.5 * s * (1.0 - s);
        let (p, tp) = on_revolution(|z| 0.5 * z, theta, h, 0.0);
        let (q, tq) = on_revolution(|z| 0.5 * z, theta, h, 1.0);
        on_face(&cone, p, tp, q, tq, 8.0);

        // a sphere of radius 10: latitude phi, longitude theta
        let sphere = Face {
            point: Vec3::new(0.0, 0.0, 0.0),
            kind: FaceKind::Sphere,
            radius: 10.0,
            ..Face::default()
        };
        let x = |s: f64| {
            let (t, f) = (0.3 + 0.6 * s, 0.2 + 0.3 * s + 0.2 * s * (1.0 - s));
            Vec3::new(
                10.0 * det::cos(f) * det::cos(t),
                10.0 * det::cos(f) * det::sin(t),
                10.0 * det::sin(f),
            )
        };
        let d = 1e-6;
        let tan = |s: f64| (x(s + d) - x(s - d)).unitize().unwrap();
        on_face(&sphere, x(0.0), tan(0.0), x(1.0), tan(1.0), 10.0);

        // a plane
        let plane = Face::plane(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.0));
        on_face(
            &plane,
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.2, 0.0).unitize().unwrap(),
            Vec3::new(3.0, 2.0, 1.0),
            Vec3::new(0.2, 1.0, 0.0).unitize().unwrap(),
            3.0,
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
