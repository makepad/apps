
    //! The station against the closed forms on circle sections: a foot at straight
    //! distance d along a section of curvature k, from the edge along t with w the normal
    //! toward the other support, is `C + d (cos β t + sin β w)`, `β = asin(d k / 2)`.
    use super::*;
    use crate::blend::fillet_section::station::as_b_spline;
    use crate::geom::extent2d::Extent2d;
    use crate::math::Vec2;
    use crate::surface::plane::Plane;
    use crate::surface::sphere::{Sphere, SphereOptions};

    const R: f64 = 5.0;

    /// The flat face z = 0 of the hemisphere.
    fn flat() -> Surface {
        Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0),
        ))
    }

    /// The ball of radius 5 about the origin.
    fn ball(k: &Kernel) -> Surface {
        let mut sp = Sphere::new(
            k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(-30.0, -80.0, 120.0, 80.0),
            R,
            SphereOptions::default(),
        )
        .unwrap();
        sp.make_nurb(k).unwrap();
        Surface::from(sp)
    }

    /// The (u, v) of `p` on `s` (a test's inversion: a grid, then Gauss-Newton).
    fn uv_of(k: &Kernel, s: &Surface, p: Point3) -> Point2 {
        let dom = as_b_spline(k, s).unwrap().unwrap().natural_uv_domain();
        let (lo, hi) = (dom.min, dom.max);
        let mut best = (f64::INFINITY, lo);
        for i in 0..=40 {
            for j in 0..=40 {
                let uv = Point2::new(
                    lo.x + (hi.x - lo.x) * f64::from(i) / 40.0,
                    lo.y + (hi.y - lo.y) * f64::from(j) / 40.0,
                );
                let (q, _, _) = support_jet(k, s, uv).unwrap();
                let e = (q - p).length();
                if e < best.0 {
                    best = (e, uv);
                }
            }
        }
        let mut uv = best.1;
        for _ in 0..60 {
            let (q, su, sv) = support_jet(k, s, uv).unwrap();
            let r = p - q;
            let gram = [[su.dot(su), su.dot(sv)], [su.dot(sv), sv.dot(sv)]];
            let [du, dv] = times(&inverse_of_columns2(&gram).unwrap(), [su.dot(r), sv.dot(r)]);
            uv = Point2::new(uv.x + du, uv.y + dv);
        }
        let (q, _, _) = support_jet(k, s, uv).unwrap();
        assert!((q - p).length() < 1e-12, "{p:?} not on the support");
        uv
    }

    /// The rim `C(s) = R (cos s, sin s, 0)`.
    fn rim(s: f64) -> EdgeJet {
        let (sn, cs) = det::sin_cos(s);
        EdgeJet {
            point: Point3::new(R * cs, R * sn, 0.0),
            d1: Vec3::new(-R * sn, R * cs, 0.0),
            d2: Vec3::new(-R * cs, -R * sn, 0.0),
        }
    }

    /// The foot on a circle (or line, k = 0) section, in closed form.
    fn section_foot(c: Point3, t: Vec3, w: Vec3, k: f64, d: f64) -> Point3 {
        let (sb, cb) = det::sin_cos(det::asin(0.5 * d * k));
        c + (t * cb + w * sb) * d
    }

    fn close(a: Point3, b: Point3, tol: f64) -> bool {
        (a - b).length() <= tol
    }

    /// The hemisphere of radius 5 at 2 on the flat and 1 on the ball: the flat foot at radius
    /// 3, the ball's at radius 4.9 and height 3 sqrt(11) / 10, at every station.
    #[test]
    fn a_hemisphere_rim_s_feet_are_its_closed_forms() {
        let k = Kernel::default();
        let (fl, bl) = (flat(), ball(&k));
        for s in [0.0_f64, 0.3, 0.75, 1.2] {
            let e = rim(s);
            let out = Vec3::new(det::cos(s), det::sin(s), 0.0);
            let flat_foot = out * 3.0;
            let ball_foot = out * 4.9 + Vec3::Z * (3.0 * 11.0_f64.sqrt() / 10.0);
            for (support, into, d, want) in
                [(&fl, -out, 2.0, flat_foot), (&bl, Vec3::Z, 1.0, ball_foot)]
            {
                let uv = uv_of(&k, support, e.point);
                let t = setback_tangent(&k, support, uv, &e, into).unwrap().unwrap();
                let start = setback_start(&k, support, uv, t, d).unwrap().unwrap();
                let foot = setback_foot(&k, support, &e, d, start).unwrap().unwrap();
                assert!(close(t, into, 1e-12), "{t:?}");
                assert!(close(foot.point, want, 1e-12), "s {s}: {foot:?} {want:?}");
                // the section's closed form gives the same foot
                let k_sec = if d == 1.0 { 1.0 / R } else { 0.0 };
                let section = section_foot(e.point, into, -out, k_sec, d);
                assert!(close(foot.point, section, 1e-12), "{section:?}");
                // the foot's motion in d: the section's tangent at the foot, scaled so that
                // the distance from the edge grows at rate 1
                let g = foot.point - e.point;
                assert!((g.dot(foot.along) / d - 1.0).abs() < 1e-10, "{foot:?}");
                assert!(foot.along.dot(e.d1).abs() < 1e-10, "{foot:?}");
            }
        }
    }

    /// A chord on the hemisphere rim, a right angle with one circle of curvature `k = 1/5`:
    /// equal setbacks d put the feet `c = sqrt(2 d² − k d³)` apart.
    #[test]
    fn a_chord_s_setback_on_the_hemisphere_rim() {
        let k = Kernel::default();
        let (fl, bl) = (flat(), ball(&k));
        for s in [0.0_f64, 0.9] {
            let e = rim(s);
            let out = Vec3::new(det::cos(s), det::sin(s), 0.0);
            let uvs = [uv_of(&k, &fl, e.point), uv_of(&k, &bl, e.point)];
            let t1 = setback_tangent(&k, &fl, uvs[0], &e, -out).unwrap().unwrap();
            let t2 = setback_tangent(&k, &bl, uvs[1], &e, Vec3::Z)
                .unwrap()
                .unwrap();
            for d in [0.3_f64, 1.0, 1.5, 3.0] {
                let c = (2.0 * d * d - d * d * d / R).sqrt();
                let got = chord_setback(&k, [&fl, &bl], &e, uvs, [t1, t2], c)
                    .unwrap()
                    .unwrap();
                assert!(
                    (got.d - d).abs() <= 1e-12 * (1.0 + d),
                    "s {s} d {d}: {got:?}"
                );
                let [f1, f2] = got.feet;
                assert!(close(f1.point, e.point - out * d, 1e-11), "{f1:?}");
                let want = section_foot(e.point, Vec3::Z, -out, 1.0 / R, d);
                assert!(close(f2.point, want, 1e-11), "{f2:?}");
            }
            // past the largest chord the rim's sections give (c² = 2d² − d³/5 peaks at
            // d = 20/3, c² = 800/27 < 36): no setback on the growing branch
            assert!(chord_setback(&k, [&fl, &bl], &e, uvs, [t1, t2], 6.0)
                .unwrap()
                .is_none());
            assert!(chord_setback(&k, [&fl, &bl], &e, uvs, [t1, t2], f64::NAN)
                .unwrap()
                .is_none());
        }
    }

    /// Between two planes the setbacks are straight lines on them: today's feet.
    #[test]
    fn between_planes_the_feet_are_the_straight_setbacks() {
        let k = Kernel::default();
        // a 60 degree wedge along the x axis: z = 0 (into +y) and the plane through x at 60
        let a = std::f64::consts::FRAC_PI_3;
        let dir = Vec3::new(0.0, det::cos(a), det::sin(a));
        let p1 = flat();
        let p2 = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            dir,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0),
        ));
        let e = EdgeJet {
            point: Point3::new(1.5, 0.0, 0.0),
            d1: Vec3::new(2.0, 0.0, 0.0),
            d2: Vec3::ZERO,
        };
        for (support, into, d) in [(&p1, Vec3::Y, 1.5), (&p2, dir, 2.0)] {
            let uv = uv_of(&k, support, e.point);
            let t = setback_tangent(&k, support, uv, &e, into).unwrap().unwrap();
            let start = setback_start(&k, support, uv, t, d).unwrap().unwrap();
            let foot = setback_foot(&k, support, &e, d, start).unwrap().unwrap();
            assert!(close(foot.point, e.point + into * d, 1e-13), "{foot:?}");
        }
        // a chord of 1 on the wedge: equal setbacks of 1 / (2 sin 30) = 1
        let uvs = [uv_of(&k, &p1, e.point), uv_of(&k, &p2, e.point)];
        let ts = [Vec3::Y, dir];
        let got = chord_setback(&k, [&p1, &p2], &e, uvs, ts, 1.0)
            .unwrap()
            .unwrap();
        assert!((got.d - 1.0).abs() < 1e-14, "{got:?}");
    }

    /// Hostile setbacks and a tangent edge give no foot, never a panic.
    #[test]
    fn hostile_inputs_give_no_foot() {
        let k = Kernel::default();
        let fl = flat();
        let e = rim(0.0);
        let uv = uv_of(&k, &fl, e.point);
        for d in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(setback_foot(&k, &fl, &e, d, uv).unwrap().is_none());
            assert!(setback_start(&k, &fl, uv, -Vec3::X, d).unwrap().is_none());
        }
        // an edge normal to the support has no tangent into it
        let normal = EdgeJet { d1: Vec3::Z, ..e };
        assert!(setback_tangent(&k, &fl, uv, &normal, -Vec3::X)
            .unwrap()
            .is_none());
        // past the ball's diameter there is no foot at all
        let bl = ball(&k);
        let ub = uv_of(&k, &bl, e.point);
        let t = setback_tangent(&k, &bl, ub, &e, Vec3::Z).unwrap().unwrap();
        let start = setback_start(&k, &bl, ub, t, 11.0).unwrap().unwrap();
        assert!(setback_foot(&k, &bl, &e, 11.0, start).unwrap().is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
