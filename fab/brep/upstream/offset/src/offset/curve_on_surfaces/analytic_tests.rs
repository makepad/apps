
    use super::super::norm_down;
    use super::*;
    use crate::math::det;

    /// The curve in a surface's own axes stands for the one given ([`Local`], module docs): put
    /// back by the stored axes, each of its points is within `error` of the curve's, and that
    /// is rounding only, for a rational curve 10 m out on leaning axes.
    #[test]
    fn a_curve_in_its_surfaces_axes_stands_for_the_one_given() {
        let k = Kernel::default();
        let at = Vec3::new(9_000.0, -10_000.0, 3_000.0);
        let (x, y) = (Vec3::new(2.0, -2.0, 1.0), Vec3::new(1.0, 2.0, 2.0));
        let s = Surface::from(
            Cone::new_unbounded(&k, at, x, y, 8.0, 10.0, false, false).expect("cone"),
        );
        let SurfaceKind::Cone(c) = s.kind() else {
            panic!("a cone")
        };
        let pos = c.rev().position();
        // a quarter circle about the axis, 5 up it, as a rational quadratic
        let (ax, ay, az) = (pos.x_axis(), pos.y_axis(), pos.z_axis());
        let w = 0.5_f64.sqrt();
        let mut pw = Vec::new();
        for (a, b, w) in [(9.0, 0.0, 1.0), (9.0, 9.0, w), (0.0, 9.0, 1.0)] {
            let p = at + ax * a + ay * b + az * 5.0;
            pw.extend_from_slice(&[p.x * w, p.y * w, p.z * w, w]);
        }
        let u = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let given = NurbsCurve { p: 2, n: 3, u, pw };
        let local = Local::of(&given, &s).expect("local");
        assert!(local.error > 0.0 && local.error < 1e-10, "{}", local.error);
        let point =
            |c: &NurbsCurve, t: f64| curve_derivs_over(c, Ivl::from(t), 0, None).expect("point")[0];
        for i in 0..=64 {
            let t = f64::from(i) / 64.0;
            let q = point(&local.curve, t);
            let back = add(
                add(scale(v3(ax), q.x), scale(v3(ay), q.y)),
                add(scale(v3(az), q.z), v3(at)),
            );
            // (at least this far: the two enclosures' own widths are left out)
            let off = norm_down(sub(point(&given, t), back));
            assert!(off <= local.error, "{t}: {off} past {}", local.error);
        }
    }

    /// The cone-frame allowance's lemma (module docs): for axes off orthonormal by a
    /// residual `r`, every unit direction `w` across `Z` is within `5 r` of some
    /// `c(u) = cos u X + sin u Y`, and the allowance `8 r (|R| + ...)` covers `5 r |R|`.
    /// Checked on skewed frames with `r` far above the ulps allowed (so the effect is not
    /// lost in rounding); the sampled minimum over `u` bounds the true one from above.
    #[test]
    fn a_skewed_frame_reaches_every_direction_within_five_residuals() {
        for (i, &e) in [1e-6, 1e-5, 1e-4].iter().enumerate() {
            let s = f64::from(u8::try_from(i).expect("index")) + 1.0;
            let x = Vec3::new(1.0 + 0.3 * e, 0.7 * e * s, -0.4 * e);
            let y = Vec3::new(-0.5 * e, 1.0 - 0.2 * e, 0.6 * e / s);
            let z = Vec3::new(0.3 * e, -0.8 * e, 1.0 + 0.1 * e);
            let r = frame_residual(&[v3(x), v3(y), v3(z)]);
            assert!(r > 0.0 && r <= 1e-3, "{r}");
            let zl = (z.x * z.x + z.y * z.y + z.z * z.z).sqrt();
            let zh = Vec3::new(z.x / zl, z.y / zl, z.z / zl);
            // an orthonormal pair across Z
            let a = {
                let d = x.x * zh.x + x.y * zh.y + x.z * zh.z;
                let p = Vec3::new(x.x - d * zh.x, x.y - d * zh.y, x.z - d * zh.z);
                let l = (p.x * p.x + p.y * p.y + p.z * p.z).sqrt();
                Vec3::new(p.x / l, p.y / l, p.z / l)
            };
            let b = Vec3::new(
                zh.y * a.z - zh.z * a.y,
                zh.z * a.x - zh.x * a.z,
                zh.x * a.y - zh.y * a.x,
            );
            for j in 0..64 {
                let th = f64::from(j) * core::f64::consts::TAU / 64.0;
                let w = Vec3::new(
                    det::cos(th) * a.x + det::sin(th) * b.x,
                    det::cos(th) * a.y + det::sin(th) * b.y,
                    det::cos(th) * a.z + det::sin(th) * b.z,
                );
                let mut best = f64::INFINITY;
                for n in 0..20_000 {
                    let u = th - 0.01 + 0.02 * f64::from(n) / 20_000.0;
                    let c = Vec3::new(
                        det::cos(u) * x.x + det::sin(u) * y.x,
                        det::cos(u) * x.y + det::sin(u) * y.y,
                        det::cos(u) * x.z + det::sin(u) * y.z,
                    );
                    let d = Vec3::new(c.x - w.x, c.y - w.y, c.z - w.z);
                    best = best.min((d.x * d.x + d.y * d.y + d.z * d.z).sqrt());
                }
                assert!(best <= 5.0 * r, "r {r} direction {j}: {best}");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
